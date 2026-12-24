use kg_domain::{Conversation, EventKind, NoticeSeverity, ThreadId, ThreadStatus};

use super::control::send;
use super::cursor::align;
use super::event::{Replay, Restored, SessionSupport};
use super::link::AcpCommand;
use super::link::{Edit, EditOutcome};
use super::option::{agent_options, carried, default_mode, kept, last_options, mode_name, settled};
use super::prompt::send_turn;
use crate::host::database::Result;
use crate::thread::status::status;
use crate::workspace::WorkspaceHandle;

const NOT_RESTORED: &str =
    "This is a new chat with the agent; the earlier conversation is not restored.";
const REWOUND: &str = "This conversation was rewound to before this message; files the removed replies changed are still in the folder.";

fn edit_lead(edit: &Edit) -> String {
    if edit.history.trim().is_empty() {
        REWOUND.to_owned()
    } else {
        format!("{}\n\n{REWOUND}", edit.history.trim())
    }
}

// A session's open is also where a message held while the agent was away goes.
pub(super) async fn session_opened(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    at: kg_domain::Timestamp,
    again: bool,
    opened: Opened,
    support: SessionSupport,
) -> Result<()> {
    let edit = handle.update(|workspace, _| {
        workspace
            .runs
            .get_mut(id)
            .and_then(|run| run.acp.as_mut())
            .and_then(|acp| {
                acp.files = Some(support.files);
                acp.note = support.note;
                acp.edit.take()
            })
    })?;
    if let Some(edit) = &edit {
        edit.rewound
            .store(true, std::sync::atomic::Ordering::Release);
        handle.hold(crate::workspace::Hold::Rewind).await;
        let rewind = vec![EventKind::Rewound {
            before_seq: edit.seq,
        }];
        if let Err(error) = handle.events(id.clone(), rewind).await {
            edit.rewound
                .store(false, std::sync::atomic::Ordering::Release);
            return Err(error);
        }
    }
    let Opened {
        session,
        restored,
        options,
        replay,
        pinned,
    } = opened;
    let opened_result: Result<()> = async {
        named(
            handle,
            id,
            at,
            again,
            Named {
                session,
                restored: &restored,
                options: &options,
                pinned: &pinned,
                seeded: edit.as_ref().is_some_and(|edit| edit.cursor.is_none()),
            },
        )
        .await?;
        let database = handle.database()?;
        let lookup = id.clone();
        database
            .call(move |store| store.set_forks(&lookup, support.forks))
            .await?;
        handle.refresh().await?;
        align(handle, id, &replay).await?;
        Ok(())
    }
    .await;
    if let Err(error) = opened_result {
        if let Some(edit) = edit {
            let _ = edit
                .opened
                .send(EditOutcome::FailedAfterRewind(error.to_string()))
                .await;
        }
        return Err(error);
    }
    let Some(edit) = edit else {
        crate::thread::queue::drain(handle, id).await;
        return Ok(());
    };
    send_edit(handle, id, edit).await
}

async fn send_edit(handle: &WorkspaceHandle, id: &ThreadId, edit: Edit) -> Result<()> {
    let lead = edit_lead(&edit);
    let result = send_turn(
        handle,
        id,
        &edit.text,
        edit.attachments,
        super::prompt::Opening::Edit(&lead),
        None,
    )
    .await;
    match result {
        Ok(_) => {
            let _ = edit.opened.send(EditOutcome::Opened).await;
            Ok(())
        }
        Err(error) => {
            let _ = edit
                .opened
                .send(EditOutcome::FailedAfterRewind(error.to_string()))
                .await;
            Err(error)
        }
    }
}

async fn initial_options(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    options: &[kg_domain::ThreadOption],
    again: bool,
    pinned: &[String],
) -> Result<Vec<(String, String)>> {
    if again {
        return Ok(without_pinned(
            kept(&last_options(handle, id).await?, options),
            pinned,
        ));
    }
    let (provider, mut parent_id) = handle.read_thread(id, |thread| {
        (
            thread.record().provider.clone(),
            thread.record().parent_thread_id.clone(),
        )
    })?;
    if parent_id.is_none() {
        let database = handle.database()?;
        let lookup = id.clone();
        parent_id = database
            .call(move |store| store.fork_from(&lookup))
            .await?
            .map(|from| from.thread);
    }
    let parent_options = match parent_id {
        Some(parent_id) => last_options(handle, &parent_id).await?,
        None => Vec::new(),
    };
    let mut asked = if parent_options.is_empty() {
        carried(&agent_options(handle, provider).await?, options)
    } else {
        carried(&parent_options, options)
    };
    let has_mode = asked.iter().any(|(id, _)| {
        options
            .iter()
            .find(|option| &option.id == id)
            .is_some_and(kg_domain::ThreadOption::is_mode)
    });
    if !has_mode {
        let database = handle.database()?;
        let preferred = database
            .call(|store| store.setting(kg_domain::prefs::DEFAULT_ACP_MODE))
            .await?;
        if let Some(preferred) = preferred.as_ref().and_then(serde_json::Value::as_str)
            && let Some(chosen) = default_mode(options, preferred)
        {
            asked.push(chosen);
        }
    }
    Ok(without_pinned(asked, pinned))
}

fn without_pinned(asked: Vec<(String, String)>, pinned: &[String]) -> Vec<(String, String)> {
    asked
        .into_iter()
        .filter(|(id, _)| !pinned.contains(id))
        .collect()
}

pub(super) struct Opened {
    pub(super) session: String,
    pub(super) restored: Restored,
    pub(super) options: Vec<kg_domain::ThreadOption>,
    pub(super) replay: Replay,
    pub(super) pinned: Vec<String>,
}

struct Named<'a> {
    session: String,
    restored: &'a Restored,
    options: &'a [kg_domain::ThreadOption],
    pinned: &'a [String],
    seeded: bool,
}

async fn named(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    at: kg_domain::Timestamp,
    again: bool,
    opened: Named<'_>,
) -> Result<()> {
    let Named {
        session,
        restored,
        options,
        pinned,
        seeded,
    } = opened;
    handle.thread(id)?;
    handle
        .events_at(id.clone(), at, vec![EventKind::Started])
        .await?;
    status(handle, id, ThreadStatus::Active).await?;
    // A fresh session starts on the model, effort, and non-risky mode the parent or agent last
    // used. Start again asks for what this thread recorded, which includes the mode.
    let asked = initial_options(handle, id, options, again, pinned).await?;
    if !options.is_empty() {
        let kinds = vec![EventKind::Options {
            options: options.to_vec(),
        }];
        handle.events(id.clone(), kinds).await?;
    }
    // The log keeps the person's last choice; a fresh session comes back in the agent's own first
    // mode, so Start again asks for what the thread already recorded, and names the mode it brings
    // back.
    for (option, value) in asked {
        if settled(options, &option, &value) {
            continue;
        }
        let named = mode_name(options, &option, &value);
        let _ = send(handle, id, AcpCommand::SetOption { option, value });
        if let Some(name) = named {
            notice(handle, id, &format!("Mode restored: {name}")).await?;
        }
    }
    let database = handle.database()?;
    let conversation = match session.parse::<Conversation>() {
        Ok(conversation) => conversation,
        Err(error) => {
            let kinds = vec![EventKind::Notice {
                severity: NoticeSeverity::Warning,
                text: format!("the agent named a session kagan cannot store: {error}"),
            }];
            return handle.events(id.clone(), kinds).await;
        }
    };
    let previous = database.conversation(id).await?;
    let thread_id = id.clone();
    // One claim for both starts: an id another thread holds is never stored, and a late answer
    // from a start the thread has left is not stored either.
    let saved = database
        .call(move |store| store.claim_conversation(&thread_id, &conversation, previous, at))
        .await?;
    if !saved {
        let kinds = vec![EventKind::Notice {
            severity: NoticeSeverity::Warning,
            text: "the agent named a session another thread holds, so kagan did not store it"
                .into(),
        }];
        handle.events(id.clone(), kinds).await?;
    }
    match restored {
        Restored::Loaded | Restored::Forked => Ok(()),
        Restored::New if !again || seeded => Ok(()),
        Restored::New => notice(handle, id, NOT_RESTORED).await,
        Restored::Refused(error) => {
            let text = format!(
                "the agent could not load the earlier conversation, so this is a new chat: {error}"
            );
            notice(handle, id, &text).await
        }
    }
}

async fn notice(handle: &WorkspaceHandle, id: &ThreadId, text: &str) -> Result<()> {
    let kinds = vec![EventKind::Notice {
        severity: NoticeSeverity::Info,
        text: text.to_owned(),
    }];
    handle.events(id.clone(), kinds).await
}
