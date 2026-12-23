use gpui::{AsyncApp, Entity, WeakEntity};
use kg_domain::{Conversation, EventKind, NoticeSeverity, ThreadId, ThreadStatus};

use super::control::send;
use super::cursor::align;
use super::event::{Replay, Restored, SessionSupport};
use super::link::AcpCommand;
use super::link::{Edit, EditOutcome};
use super::option::{agent_options, carried, default_mode, kept, last_options, mode_name, settled};
use super::prompt::send_turn;
use crate::Thread;
use crate::Workspace;
use crate::common::closed;
use crate::host::database::Result;
use crate::thread::status::status;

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
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    at: kg_domain::Timestamp,
    again: bool,
    opened: Opened,
    support: SessionSupport,
    cx: &mut AsyncApp,
) -> Result<()> {
    let edit = this
        .update(cx, |workspace, _| {
            workspace
                .runs
                .get_mut(id)
                .and_then(|run| run.acp.as_mut())
                .and_then(|acp| {
                    acp.files = Some(support.files);
                    acp.note = support.note;
                    acp.edit.take()
                })
        })
        .map_err(closed)?;
    if let Some(edit) = &edit {
        Workspace::events(
            this,
            id.clone(),
            vec![EventKind::Rewound {
                before_seq: edit.seq,
            }],
            cx,
        )
        .await?;
    }
    let Opened {
        session,
        restored,
        options,
        replay,
        pinned,
    } = opened;
    let named = named(
        this,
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
        cx,
    )
    .await;
    if let Err(error) = named {
        if let Some(edit) = edit {
            let _ = edit
                .opened
                .send(EditOutcome::FailedBeforeRewind(error.to_string()))
                .await;
        }
        return Err(error);
    }
    let database = crate::workspace::database(this, cx)?;
    let lookup = id.clone();
    database
        .call(move |store| store.set_forks(&lookup, support.forks))
        .await?;
    Workspace::refresh(this, cx).await?;
    align(this, id, &replay, cx).await?;
    let Some(edit) = edit else {
        let handle = crate::workspace::WorkspaceHandle::new(this, cx);
        crate::thread::queue::drain(&handle, id).await;
        return Ok(());
    };
    send_edit(this, id, edit, cx).await
}

async fn send_edit(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    edit: Edit,
    cx: &mut AsyncApp,
) -> Result<()> {
    let lead = edit_lead(&edit);
    let result = send_turn(
        this,
        id,
        &edit.text,
        edit.attachments,
        super::prompt::Opening::Edit(&lead),
        None,
        cx,
    )
    .await;
    crate::thread::queue::release(&crate::workspace::WorkspaceHandle::new(this, cx), id);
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
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    thread: &Entity<Thread>,
    options: &[kg_domain::ThreadOption],
    again: bool,
    pinned: &[String],
    cx: &mut AsyncApp,
) -> Result<Vec<(String, String)>> {
    if again {
        return Ok(without_pinned(
            kept(&last_options(this, id, cx).await?, options),
            pinned,
        ));
    }
    let (provider, mut parent_id) = thread.read_with(cx, |thread, _| {
        (
            thread.record().provider.clone(),
            thread.record().parent_thread_id.clone(),
        )
    });
    if parent_id.is_none() {
        let database = crate::workspace::database(this, cx)?;
        let lookup = id.clone();
        parent_id = database
            .call(move |store| store.fork_from(&lookup))
            .await?
            .map(|from| from.thread);
    }
    let parent_options = match parent_id {
        Some(parent_id) => last_options(this, &parent_id, cx).await?,
        None => Vec::new(),
    };
    let mut asked = if parent_options.is_empty() {
        carried(&agent_options(this, provider, cx).await?, options)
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
        let database = crate::workspace::database(this, cx)?;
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
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    at: kg_domain::Timestamp,
    again: bool,
    opened: Named<'_>,
    cx: &mut AsyncApp,
) -> Result<()> {
    let Named {
        session,
        restored,
        options,
        pinned,
        seeded,
    } = opened;
    let thread = crate::workspace::thread(this, id, cx)?;
    Workspace::events_at(this, id.clone(), at, vec![EventKind::Started], cx).await?;
    status(this, &thread, ThreadStatus::Active, cx).await?;
    // A fresh session starts on the model, effort, and non-risky mode the parent or agent last
    // used. Start again asks for what this thread recorded, which includes the mode.
    let asked = initial_options(this, id, &thread, options, again, pinned, cx).await?;
    if !options.is_empty() {
        let kinds = vec![EventKind::Options {
            options: options.to_vec(),
        }];
        Workspace::events(this, id.clone(), kinds, cx).await?;
    }
    // The log keeps the person's last choice; a fresh session comes back in the agent's own first
    // mode, so Start again asks for what the thread already recorded, and names the mode it brings
    // back.
    for (option, value) in asked {
        if settled(options, &option, &value) {
            continue;
        }
        let named = mode_name(options, &option, &value);
        let _ = send(this, id, AcpCommand::SetOption { option, value }, cx);
        if let Some(name) = named {
            notice(this, id, &format!("Mode restored: {name}"), cx).await?;
        }
    }
    let database = crate::workspace::database(this, cx)?;
    let conversation = match session.parse::<Conversation>() {
        Ok(conversation) => conversation,
        Err(error) => {
            let kinds = vec![EventKind::Notice {
                severity: NoticeSeverity::Warning,
                text: format!("the agent named a session kagan cannot store: {error}"),
            }];
            return Workspace::events(this, id.clone(), kinds, cx).await;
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
        Workspace::events(this, id.clone(), kinds, cx).await?;
    }
    match restored {
        Restored::Loaded | Restored::Forked => Ok(()),
        Restored::New if !again || seeded => Ok(()),
        Restored::New => notice(this, id, NOT_RESTORED, cx).await,
        Restored::Refused(error) => {
            let text = format!(
                "the agent could not load the earlier conversation, so this is a new chat: {error}"
            );
            notice(this, id, &text, cx).await
        }
    }
}

async fn notice(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    text: &str,
    cx: &mut AsyncApp,
) -> Result<()> {
    let kinds = vec![EventKind::Notice {
        severity: NoticeSeverity::Info,
        text: text.to_owned(),
    }];
    Workspace::events(this, id.clone(), kinds, cx).await
}
