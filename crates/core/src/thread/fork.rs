use gpui::{AsyncApp, WeakEntity};
use kg_domain::{
    EnvironmentSpec, EventKind, ForkSource, Link, NoticeSeverity, OpError, OpResult, Role,
    ThreadId, ThreadStatus,
};

use crate::common::closed;
use crate::host::database::Result;
use crate::{Requester, Workspace};

use super::acp::{Edit, EditOutcome, Open};
use super::history::{FALLBACK_CONTINUE_SUFFIX, bounded_history};
use super::queue;

pub(crate) async fn history_before(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    before: u64,
    cx: &mut AsyncApp,
) -> Result<String> {
    let database = crate::workspace::database(this, cx)?;
    let lookup = id.clone();
    let events = database
        .call(move |store| {
            store.events(
                &lookup,
                kg_store::SeqRange {
                    after: None,
                    before: Some(before),
                },
                None,
                kg_domain::Order::Desc,
                Some("message"),
            )
        })
        .await?;
    let mut events = events;
    events.reverse();
    Ok(bounded_history(events))
}

pub(crate) async fn edit_sent(
    this: &WeakEntity<Workspace>,
    id: ThreadId,
    seq: u64,
    text: String,
    requester: Option<Requester>,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let thread = crate::workspace::thread(this, &id, cx)?;
    let record = thread.read_with(cx, |thread, _| thread.record.clone());
    if record.link != Link::Acp {
        return Err(OpError::Invalid(
            "only a chat message can be edited and rerun".into(),
        ));
    }
    if record.archived_at.is_some() {
        return Err(OpError::Invalid(
            "restore the thread before editing it".into(),
        ));
    }
    let mut validated = edit_target(this, &id, seq, &text, cx).await?;
    let busy = this
        .update(cx, |workspace, _| {
            workspace
                .runs
                .get(&id)
                .and_then(|run| run.acp.as_ref())
                .is_some_and(super::acp::Acp::editing)
        })
        .map_err(closed)?;
    if busy {
        return Err(OpError::Invalid("an edit is already starting".into()));
    }
    if requester.is_some() {
        crate::workspace::approve(
            Some(id.clone()),
            requester,
            "Edit and rerun this message?".into(),
            "Edit and rerun",
            cx,
        )
        .await?;
        if thread.read_with(cx, |thread, _| thread.record.archived_at.is_some()) {
            return Err(OpError::Invalid(
                "restore the thread before editing it".into(),
            ));
        }
        validated = edit_target(this, &id, seq, &text, cx).await?;
    }
    let (conversation, cursor, seq, attachments) = validated;
    let history = match &cursor {
        Some(_) => String::new(),
        None => history_before(this, &id, seq, cx).await?,
    };
    let handle = crate::workspace::WorkspaceHandle::new(this, cx);
    super::queue::hold_for_edit(&handle, &id)?;
    let was_running = thread.read_with(cx, |thread, _| thread.running());
    if was_running && let Err(error) = super::halt::stop(this, &thread, cx).await {
        super::queue::release(&handle, &id);
        return Err(error);
    }
    if let Err(error) = super::status::status(this, &thread, ThreadStatus::Starting, cx).await {
        super::queue::release(&handle, &id);
        return Err(error);
    }
    let (opened, waited) = async_channel::bounded(1);
    let edit = Edit {
        source: conversation,
        cursor,
        history,
        seq,
        text,
        attachments,
        opened,
    };
    if super::acp::start(
        this,
        &thread,
        super::conversation::Start::Again,
        Open::Edit(edit),
        cx,
    )
    .await
    .is_err()
    {
        return abandon_edit(this, &id, was_running, None, cx).await;
    }
    match waited.recv().await {
        Ok(EditOutcome::Opened) => Ok(OpResult::Done),
        Ok(EditOutcome::FailedBeforeRewind(reason)) => {
            abandon_edit(this, &id, was_running, Some(reason), cx).await
        }
        Ok(EditOutcome::FailedAfterRewind(reason)) => Err(OpError::Failed(format!(
            "the conversation rewound, but the edited message could not be sent: {reason}"
        ))),
        Err(_) => abandon_edit(this, &id, was_running, None, cx).await,
    }
}

async fn edit_target(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    seq: u64,
    text: &str,
    cx: &mut AsyncApp,
) -> Result<(
    kg_domain::Conversation,
    Option<kg_domain::Cursor>,
    u64,
    Vec<kg_domain::Attachment>,
)> {
    let database = crate::workspace::database(this, cx)?;
    let lookup = id.clone();
    let events = database
        .call(move |store| {
            store.events(
                &lookup,
                kg_store::SeqRange {
                    after: seq.checked_sub(1),
                    before: Some(seq + 1),
                },
                None,
                kg_domain::Order::Asc,
                Some("message"),
            )
        })
        .await?;
    let original = events
        .into_iter()
        .find(|event| event.seq == seq)
        .ok_or_else(|| OpError::NotFound(format!("event {seq} not found")))?;
    let EventKind::Message {
        role: Role::User,
        attachments,
        ..
    } = original.kind
    else {
        return Err(OpError::NotFound(format!(
            "event {seq} is not one of your messages"
        )));
    };
    let conversation = database
        .conversation(id)
        .await?
        .ok_or_else(|| OpError::Invalid("the thread has no conversation yet".into()))?;
    let lookup = id.clone();
    let cursor = database
        .call(move |store| store.fork_cursor(&lookup, seq))
        .await?;
    if text.trim().is_empty() && attachments.is_empty() {
        return Err(OpError::Invalid(
            "the edited message needs text or a file".into(),
        ));
    }
    Ok((conversation, cursor, seq, attachments))
}

async fn abandon_edit(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    was_running: bool,
    reason: Option<String>,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let handle = crate::workspace::WorkspaceHandle::new(this, cx);
    super::queue::release(&handle, id);
    if was_running {
        let _ = super::start::start_again(this, id.clone(), cx).await;
    } else if let Ok(thread) = crate::workspace::thread(this, id, cx) {
        let _ = super::status::status(this, &thread, ThreadStatus::Idle, cx).await;
    }
    Err(match reason {
        Some(reason) => OpError::Failed(format!(
            "the agent could not edit the conversation: {reason}; nothing changed"
        )),
        None => {
            OpError::Failed("the agent could not edit the conversation; nothing changed".into())
        }
    })
}

async fn fork_start(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    after: Option<u64>,
    cx: &mut AsyncApp,
) -> Result<(
    kg_domain::Conversation,
    Option<u64>,
    Option<kg_domain::Cursor>,
)> {
    let database = crate::workspace::database(this, cx)?;
    let conversation = database
        .conversation(id)
        .await?
        .ok_or_else(|| OpError::Invalid("the thread has no conversation yet".into()))?;
    if let Some(after) = after {
        let lookup = id.clone();
        let found = database
            .call(move |store| {
                store.events(
                    &lookup,
                    kg_store::SeqRange {
                        after: after.checked_sub(1),
                        before: Some(after + 1),
                    },
                    None,
                    kg_domain::Order::Asc,
                    None,
                )
            })
            .await?;
        if !found.iter().any(|event| event.seq == after) {
            return Err(OpError::NotFound(format!("event {after} not found")));
        }
    }
    let next = match after {
        Some(after) => {
            let lookup = id.clone();
            database
                .call(move |store| {
                    store.events(
                        &lookup,
                        kg_store::SeqRange {
                            after: Some(after),
                            before: None,
                        },
                        None,
                        kg_domain::Order::Asc,
                        Some("message"),
                    )
                })
                .await?
                .into_iter()
                .find_map(|event| match &event.kind {
                    EventKind::Message {
                        role: Role::User, ..
                    } => Some(event.seq),
                    _ => None,
                })
        }
        None => None,
    };
    let cursor = match next {
        Some(next) => {
            let lookup = id.clone();
            let cursor = database
                .call(move |store| store.fork_cursor(&lookup, next))
                .await?;
            if let Some(cursor) = cursor {
                Some(cursor)
            } else {
                let whole_session = crate::workspace::thread(this, id, cx)?
                    .read_with(cx, |thread, _| {
                        matches!(thread.forks(), kg_domain::Forks::Session { .. })
                    });
                if whole_session {
                    return Err(OpError::Invalid(
                        "this agent cannot fork before that message".into(),
                    ));
                }
                None
            }
        }
        None => None,
    };
    Ok((conversation, next, cursor))
}

pub(crate) async fn continue_in_new(
    this: &WeakEntity<Workspace>,
    id: ThreadId,
    after: Option<u64>,
    title: Option<String>,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let thread = crate::workspace::thread(this, &id, cx)?;
    let record = thread.read_with(cx, |thread, _| thread.record.clone());
    if record.link != Link::Acp {
        return Err(OpError::Invalid(
            "only a chat can continue in a new thread".into(),
        ));
    }
    if record.archived_at.is_some() {
        return Err(OpError::Invalid(
            "restore the thread before continuing it".into(),
        ));
    }
    let cannot_fork = thread.read_with(cx, |thread, _| {
        matches!(thread.forks(), kg_domain::Forks::None)
    });
    let (conversation, next, cursor) = fork_start(this, &id, after, cx).await?;
    if next.is_none() {
        let open = thread.read_with(cx, |thread, _| thread.turn.open());
        if open || queue::draining(&crate::workspace::WorkspaceHandle::new(this, cx), &id) {
            return Err(OpError::Invalid("wait for the reply to end".into()));
        }
    }
    let name = if let Some(title) = title {
        (super::run::clean_title(&title)?, true)
    } else {
        let continued = format!("{} (continued)", record.title);
        let cut: String = continued.chars().take(kg_domain::TITLE_MAX).collect();
        (super::run::clean_title(&cut)?, false)
    };
    let environment = record.environment_id.ok_or_else(|| {
        OpError::Invalid("its folder is not ready; restore it with kg environment restore".into())
    })?;
    let run = kg_domain::Run {
        project_id: record.project_id,
        program: record.provider,
        link: Link::Acp,
        title: Some(name.0),
        environment: EnvironmentSpec::Reuse {
            environment_id: environment.clone(),
        },
        visibility: None,
        parent_thread_id: None,
        quiet: false,
        lifecycle_owner_thread_id: None,
        options: Vec::new(),
        prompt: None,
        prompt_file: None,
        metadata: None,
    };
    let mut prepared = super::run::prepare(this, run, cx).await?;
    prepared.environment = crate::environment::Prepared::Inherit(environment);
    prepared.title_locked = name.1;
    let fallback = cursor.is_none() && cannot_fork;
    prepared.seed = Some(kg_store::Seed {
        from: id.clone(),
        before: next,
        fork: ForkSource {
            thread: id,
            conversation,
            cursor,
        },
    });
    prepared.seed_notice = Some(EventKind::Notice {
        severity: NoticeSeverity::Info,
        text: if fallback {
            format!(
                "Continued from \u{201c}{}\u{201d}. Both threads work in the same folder.{}",
                record.title, FALLBACK_CONTINUE_SUFFIX
            )
        } else {
            format!(
                "Continued from \u{201c}{}\u{201d}. Both threads work in the same folder.",
                record.title
            )
        },
    });
    super::run::commit(this, prepared, cx).await
}
