use gpui::{AsyncApp, WeakEntity};
use kg_domain::{
    EnvironmentSpec, Event, EventKind, ForkSource, Link, NoticeSeverity, OpError, OpResult, Role,
    ThreadId, ThreadStatus,
};

use crate::host::database::Result;
use crate::workspace::clock::closed;
use crate::{workspace::core::Workspace, workspace::waiting::Requester};

use super::queue;
use crate::thread::state::{Edit, EditOutcome, Open};

pub(crate) const FALLBACK_CONTINUE_SUFFIX: &str =
    " This is a fresh session; the earlier conversation is replayed from the transcript.";

pub(crate) fn is_fallback_notice(text: &str) -> bool {
    text.ends_with(FALLBACK_CONTINUE_SUFFIX)
}

const HISTORY_MAX_MESSAGES: usize = 20;
const HISTORY_MAX_CHARS: usize = 8000;

pub(crate) fn bounded_history(events: Vec<Event>) -> String {
    let mut rows: Vec<(String, String)> = Vec::new();
    for event in events {
        if let EventKind::Message { role, text, .. } = event.kind {
            let who = match role {
                Role::User => "You",
                Role::Agent => "Agent",
            };
            let mut line = text.trim().to_owned();
            if line.len() > 1000 {
                line.truncate(line.floor_char_boundary(1000));
            }
            if !line.is_empty() {
                rows.push((who.to_owned(), line));
            }
        }
    }
    if rows.is_empty() {
        return String::new();
    }
    if rows.len() > HISTORY_MAX_MESSAGES {
        rows.drain(..rows.len() - HISTORY_MAX_MESSAGES);
    }
    let header = "Earlier conversation (most recent last):\n";
    let budget = HISTORY_MAX_CHARS.saturating_sub(header.len());
    let mut tail_first: Vec<&(String, String)> = Vec::new();
    let mut used = 0usize;
    for row in rows.iter().rev() {
        let entry_len = row.0.len() + 2 + row.1.len() + 1;
        if used + entry_len > budget {
            break;
        }
        used += entry_len;
        tail_first.push(row);
    }
    let mut out = String::from(header);
    for (who, line) in tail_first.iter().rev() {
        out.push_str(who);
        out.push_str(": ");
        out.push_str(line);
        out.push('\n');
    }
    out
}

pub(crate) async fn history_before(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    before: u64,
    cx: &mut AsyncApp,
) -> Result<String> {
    let database = crate::workspace::clock::database(this, cx)?;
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
    let thread = crate::thread::lookup::thread(this, &id, cx)?;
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
                .is_some_and(crate::thread::state::Acp::editing)
        })
        .map_err(closed)?;
    if busy {
        return Err(OpError::Invalid("an edit is already starting".into()));
    }
    if requester.is_some() {
        crate::workspace::questions::approve(
            Some(id.clone()),
            requester,
            "Edit and rerun this message?".into(),
            "Edit and rerun",
            cx,
        )
        .await?;
        let record = thread.read_with(cx, |thread, _| thread.record.clone());
        if record.archived_at.is_some() {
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
    super::queue::hold_for_edit(this, &id, cx)?;
    let was_running = thread.read_with(cx, |thread, _| thread.running());
    if was_running && let Err(error) = super::halt::stop(this, &thread, cx).await {
        super::queue::release(this, &id, cx);
        return Err(error);
    }
    if let Err(error) = super::halt::status(this, &thread, ThreadStatus::Starting, cx).await {
        super::queue::release(this, &id, cx);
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
    if crate::thread::acp::ops::start(
        this,
        &thread,
        super::agent::Start::Again,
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
    let database = crate::workspace::clock::database(this, cx)?;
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
        .iter()
        .find(|event| event.seq == seq)
        .ok_or_else(|| OpError::NotFound(format!("event {seq} not found")))?;
    let attachments = match &original.kind {
        EventKind::Message {
            role: Role::User,
            attachments,
            ..
        } => attachments.clone(),
        _ => {
            return Err(OpError::NotFound(format!(
                "event {seq} is not one of your messages"
            )));
        }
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
    super::queue::release(this, id, cx);
    if was_running {
        let _ = super::terminal::start_again(this, id.clone(), cx).await;
    } else if let Ok(thread) = crate::thread::lookup::thread(this, id, cx) {
        let _ = super::halt::status(this, &thread, ThreadStatus::Idle, cx).await;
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
    let database = crate::workspace::clock::database(this, cx)?;
    let conversation = database
        .conversation(id)
        .await?
        .ok_or_else(|| OpError::Invalid("the thread has no conversation yet".into()))?;
    let lookup = id.clone();
    if let Some(after) = after {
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
                let forks = crate::thread::lookup::thread(this, id, cx)?
                    .read_with(cx, |thread, _| thread.forks().clone());
                if matches!(forks, kg_domain::Forks::Session { .. }) {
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
    let thread = crate::thread::lookup::thread(this, &id, cx)?;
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
    let forks = thread.read_with(cx, |thread, _| thread.forks().clone());
    let (conversation, next, cursor) = fork_start(this, &id, after, cx).await?;
    if next.is_none() {
        let open = thread.read_with(cx, |thread, _| thread.turn.open());
        if open || queue::draining(this, &id, cx) {
            return Err(OpError::Invalid("wait for the reply to end".into()));
        }
    }
    let name = if let Some(title) = title {
        (crate::thread::lookup::clean_title(&title)?, true)
    } else {
        let continued = format!("{} (continued)", record.title);
        let cut: String = continued.chars().take(kg_domain::TITLE_MAX).collect();
        (crate::thread::lookup::clean_title(&cut)?, false)
    };
    let environment = record.environment_id.clone().ok_or_else(|| {
        OpError::Invalid("its folder is not ready; restore it with kg environment restore".into())
    })?;
    let run = kg_domain::Run {
        project_id: record.project_id.clone(),
        program: record.provider.clone(),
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
    let fallback = cursor.is_none() && matches!(forks, kg_domain::Forks::None);
    prepared.seed = Some(kg_store::Seed {
        from: id.clone(),
        before: next,
        fork: ForkSource {
            thread: id.clone(),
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

#[cfg(test)]
mod tests {
    use super::*;
    use kg_domain::Timestamp;

    fn message(seq: u64, role: Role, text: &str) -> Event {
        Event {
            thread_id: ThreadId("thr_test".into()),
            seq,
            at: Timestamp(i64::try_from(seq).unwrap_or(i64::MAX)),
            kind: EventKind::Message {
                role,
                text: text.into(),
                message_id: None,
                origin: None,
                attachments: Vec::new(),
            },
        }
    }

    #[test]
    fn a_long_line_cuts_on_a_char_boundary_and_empty_rows_seed_nothing() {
        let text = format!("{}é", "a".repeat(999));
        let out = bounded_history(vec![message(1, Role::User, &text)]);
        assert!(out.starts_with("Earlier conversation"), "{out:?}");
        assert!(
            out.contains(&format!("You: {}", "a".repeat(999))),
            "{out:?}"
        );
        assert!(
            !out.contains('é'),
            "the split character is dropped, not kept half: {out:?}"
        );
        assert!(bounded_history(Vec::new()).is_empty());
        assert!(
            bounded_history(vec![message(1, Role::User, "   ")]).is_empty(),
            "blank rows seed nothing"
        );
    }

    #[test]
    fn a_budget_overrun_keeps_the_newest_turns_in_order() {
        let mut events: Vec<Event> = (0..9)
            .map(|i| {
                let role = if i % 2 == 0 { Role::User } else { Role::Agent };
                message(i, role, &format!("m{i} {}", "o".repeat(994)))
            })
            .collect();
        events.push(message(9, Role::Agent, "recent reply"));
        let out = bounded_history(events);
        assert!(out.contains("Agent: recent reply"), "{out:?}");
        assert!(out.contains("m8 "), "the newest old turn stays: {out:?}");
        assert!(
            !out.contains("m0 "),
            "the oldest turn gives way to the newest: {out:?}"
        );
        assert!(
            !out.contains("m1 "),
            "the next oldest gives way too: {out:?}"
        );
        assert!(
            out.find("m8 ").unwrap() < out.find("recent reply").unwrap(),
            "the kept turns stay chronological: {out:?}"
        );
        assert!(out.len() <= HISTORY_MAX_CHARS);
    }
}
