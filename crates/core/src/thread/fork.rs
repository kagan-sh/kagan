use kg_domain::{
    EnvironmentSpec, EventKind, ForkSource, Link, NoticeSeverity, OpError, OpResult, Role,
    ThreadId, ThreadStatus,
};

use crate::Requester;
use crate::host::database::Result;
use crate::workspace::WorkspaceHandle;

use super::acp::{Edit, EditOutcome, Open};
use super::history::{FALLBACK_CONTINUE_SUFFIX, bounded_history};
use super::queue;

pub(crate) async fn history_before(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    before: u64,
) -> Result<String> {
    let database = handle.database()?;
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
    handle: &WorkspaceHandle,
    id: ThreadId,
    seq: u64,
    text: String,
    requester: Option<Requester>,
) -> Result<OpResult> {
    let record = handle.read_thread(&id, |thread| thread.record.clone())?;
    handle.refuse_removing_project(&record.project_id)?;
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
    if requester.is_some() {
        edit_target(handle, &id, seq, &text).await?;
        handle
            .approve(
                Some(id.clone()),
                requester,
                "Edit and rerun this message?".into(),
                "Edit and rerun",
            )
            .await?;
        if handle.read_thread(&id, |thread| thread.record.archived_at.is_some())? {
            return Err(OpError::Invalid(
                "restore the thread before editing it".into(),
            ));
        }
    }
    let _preparing = PreparingProject::take(handle, record.project_id.clone())?;
    super::queue::edit_ready(handle, &id)?;
    edit_target(handle, &id, seq, &text).await?;
    let stops = super::queue::hold_for_edit(handle, &id)?;
    let gate = if super::resting::is_resting(handle, &id)? {
        match super::resting::gate(handle, &id).await {
            Ok(gate) => Some(gate),
            Err(error) => {
                release_edit(handle, &id).await;
                return Err(error);
            }
        }
    } else {
        None
    };
    let was_resting = super::resting::is_resting(handle, &id)?;
    let (opened, waited) = async_channel::bounded(1);
    let (edit, was_running) = match ready_edit(handle, &id, seq, &text, opened, stops).await {
        Ok(ready) => ready,
        Err(error) => {
            release_edit(handle, &id).await;
            return Err(error);
        }
    };
    let rewound = edit.rewound.clone();
    if super::acp::start(
        handle,
        &id,
        super::conversation::Start::Again,
        Open::Edit(edit),
        Vec::new(),
    )
    .await
    .is_err()
    {
        return abandon_edit(handle, &id, stops, was_running, was_resting, None).await;
    }
    if let Err(error) = super::resting::clear(handle, &id).await {
        release_edit(handle, &id).await;
        return Err(error);
    }
    drop(gate);
    match waited.recv().await {
        Ok(EditOutcome::Opened) => {
            release_edit(handle, &id).await;
            Ok(OpResult::Done)
        }
        Ok(EditOutcome::FailedBeforeRewind(reason)) => {
            abandon_edit(handle, &id, stops, was_running, was_resting, Some(reason)).await
        }
        Ok(EditOutcome::FailedAfterRewind(reason)) => {
            release_edit(handle, &id).await;
            Err(OpError::Failed(format!(
                "the conversation rewound, but the edited message could not be sent: {reason}"
            )))
        }
        Err(_) => {
            stopped_edit(
                handle,
                &id,
                rewound.load(std::sync::atomic::Ordering::Acquire),
            )
            .await
        }
    }
}

async fn stopped_edit(handle: &WorkspaceHandle, id: &ThreadId, rewound: bool) -> Result<OpResult> {
    release_edit(handle, id).await;
    if rewound {
        Err(OpError::Failed(
            "the conversation rewound, but the edited message could not be sent: the agent was stopped"
                .into(),
        ))
    } else {
        Err(stopped_unchanged())
    }
}

fn stopped_unchanged() -> OpError {
    OpError::Failed("the agent was stopped while editing; nothing changed".into())
}

async fn ready_edit(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    seq: u64,
    text: &str,
    opened: async_channel::Sender<EditOutcome>,
    stops: u64,
) -> Result<(Edit, bool)> {
    let (conversation, cursor, seq, attachments) = edit_target(handle, id, seq, text).await?;
    let history = match &cursor {
        Some(_) => String::new(),
        None => history_before(handle, id, seq).await?,
    };
    let was_running = handle.read_thread(id, crate::Thread::running)?;
    if was_running {
        super::halt::end(handle, id).await?;
    }
    if super::halt::stops(handle, id)? != stops {
        return Err(stopped_unchanged());
    }
    super::status::status(handle, id, ThreadStatus::Starting).await?;
    let edit = Edit {
        source: conversation,
        cursor,
        history,
        seq,
        text: text.to_owned(),
        attachments,
        opened,
        stops,
        rewound: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
    };
    Ok((edit, was_running))
}

async fn edit_target(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    seq: u64,
    text: &str,
) -> Result<(
    kg_domain::Conversation,
    Option<kg_domain::Cursor>,
    u64,
    Vec<kg_domain::Attachment>,
)> {
    handle.hold(crate::workspace::Hold::EditTarget).await;
    let database = handle.database()?;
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

pub(crate) async fn release_edit(handle: &WorkspaceHandle, id: &ThreadId) {
    super::queue::release(handle, id);
    match handle.read_thread(id, |thread| thread.record.status).ok() {
        Some(ThreadStatus::Active) => super::queue::drain(handle, id).await,
        Some(ThreadStatus::Starting) => super::queue::begin_drain(handle, id),
        _ => {}
    }
}

async fn abandon_edit(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    stops: u64,
    was_running: bool,
    was_resting: bool,
    reason: Option<String>,
) -> Result<OpResult> {
    if super::halt::stops(handle, id)? != stops {
        return stopped_edit(handle, id, false).await;
    }
    if was_running {
        let _ = super::resting::start_again_cleared(handle, id).await;
    } else if handle.thread(id).is_ok() {
        let _ = super::status::status(handle, id, ThreadStatus::Idle).await;
        if was_resting {
            let _ = super::resting::mark(handle, id).await;
        }
    }
    release_edit(handle, id).await;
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
    handle: &WorkspaceHandle,
    id: &ThreadId,
    after: Option<u64>,
) -> Result<(
    kg_domain::Conversation,
    Option<u64>,
    Option<kg_domain::Cursor>,
)> {
    let database = handle.database()?;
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
                let whole_session = handle.read_thread(id, |thread| {
                    matches!(thread.forks(), kg_domain::Forks::Session { .. })
                })?;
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

struct PreparingProject {
    handle: WorkspaceHandle,
    id: kg_domain::ProjectId,
}

impl PreparingProject {
    fn take(handle: &WorkspaceHandle, id: kg_domain::ProjectId) -> Result<Self> {
        handle.update(|workspace, _| workspace.reserve_preparing(&id))??;
        Ok(Self {
            handle: handle.clone(),
            id,
        })
    }
}

impl Drop for PreparingProject {
    fn drop(&mut self) {
        let _ = self
            .handle
            .update(|workspace, _| workspace.finish_preparing(&self.id));
    }
}

pub(crate) async fn continue_in_new(
    handle: &WorkspaceHandle,
    id: ThreadId,
    after: Option<u64>,
    title: Option<String>,
) -> Result<OpResult> {
    let record = handle.read_thread(&id, |thread| thread.record.clone())?;
    let _preparing = PreparingProject::take(handle, record.project_id.clone())?;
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
    let cannot_fork = handle.read_thread(&id, |thread| {
        matches!(thread.forks(), kg_domain::Forks::None)
    })?;
    let (conversation, next, cursor) = fork_start(handle, &id, after).await?;
    if next.is_none() {
        let open = handle.read_thread(&id, |thread| thread.turn.open())?;
        if open || queue::draining(handle, &id) {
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
    let mut prepared = super::run::prepare(handle, run).await?;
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
    super::run::commit(handle, prepared).await
}
