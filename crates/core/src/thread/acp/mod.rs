use gpui::{AsyncApp, Entity, WeakEntity};
use kg_domain::{Attachment, Conversation, Cursor, ForkSource, Link, OpError, OpResult, ThreadId};

use crate::Thread;
use crate::host::database::Result;
use crate::runtime::RuntimeTask;
use crate::thread::agent::Start;
use crate::thread::turn_state::Source;
use crate::workspace::closed;
use crate::{Workspace, thread::Raised};

pub(super) mod adapter;
mod attach;
mod client;
mod consume;
mod cursor;
mod end;
#[cfg(any(test, feature = "test"))]
pub(crate) mod fake;
mod guard;
mod launch;
mod map;
mod mention;
mod option;
mod permission;
mod pi;
mod prompt;
mod proto;
mod seen;
mod session;
mod startup;
mod transport;
mod wire;

#[cfg(test)]
#[path = "acp_test.rs"]
mod tests;

use client::{AcpCommand, FileSupport, Opening};
use consume::consume;
use end::withdraw_questions;
pub(crate) use option::last_options;
pub(super) use prompt::prompt;

const NO_AGENT: &str = "the agent is not running; start the thread again";
const NOT_A_TERMINAL: &str =
    "this is an ACP thread, not a terminal; read the transcript with kg thread events";

pub(crate) enum Open {
    Stored,
    Edit(Edit),
}

pub(crate) enum EditOutcome {
    Opened,
    FailedBeforeRewind(String),
    FailedAfterRewind(String),
}

pub(crate) struct Edit {
    pub(crate) source: Conversation,
    pub(crate) cursor: Option<Cursor>,
    pub(crate) history: String,
    pub(crate) seq: u64,
    pub(crate) text: String,
    pub(crate) attachments: Vec<Attachment>,
    pub(crate) opened: async_channel::Sender<EditOutcome>,
}

pub(crate) struct Acp {
    commands: async_channel::Sender<AcpCommand>,
    pub(super) raised: Vec<Raised>,
    // The capabilities the agent advertised, once its session opened: before that nothing is
    // known, and a prompt with files waits rather than claiming the agent cannot take them.
    files: Option<FileSupport>,
    // The session's request carried the note; before it opens, the `kg mcp` server keeps it.
    pub(crate) note: bool,
    edit: Option<Edit>,
    placed: std::collections::HashMap<String, u64>,
    prompted: Option<u64>,
    unplaced: Option<map::Cursor>,
    _connection: RuntimeTask<()>,
}

impl Acp {
    fn send(&self, command: AcpCommand) -> bool {
        self.commands.try_send(command).is_ok()
    }

    pub(super) fn editing(&self) -> bool {
        self.edit.is_some()
    }

    #[cfg(test)]
    pub(crate) fn close(&self) {
        self.commands.close();
    }
}

pub(super) async fn start(
    this: &WeakEntity<Workspace>,
    thread: &Entity<Thread>,
    start: Start,
    open: Open,
    cx: &mut AsyncApp,
) -> Result<()> {
    let record = thread.read_with(cx, |thread, _| thread.record.clone());
    let folder = crate::thread::thread_folder(this, thread, cx)?;
    crate::workspace::hold(this, crate::workspace::Hold::Start, cx).await;
    // Taken before the program starts, so what it begins in that moment counts as after the start.
    let at = crate::workspace::time(this, cx)?;
    let (conversation, fork_from) = stored(this, &record.id, cx).await?;
    let (opening, edit) = match open {
        Open::Stored => (
            match (conversation, fork_from) {
                (Some(conversation), _) => Opening::Load(conversation),
                (None, Some(from)) => Opening::Fork {
                    source: from.conversation,
                    cursor: from.cursor,
                },
                (None, None) => Opening::New,
            },
            None,
        ),
        Open::Edit(edit) => (
            match &edit.cursor {
                Some(cursor) => Opening::Fork {
                    source: edit.source.clone(),
                    cursor: Some(cursor.clone()),
                },
                None => Opening::New,
            },
            Some(edit),
        ),
    };
    let launch = match launch::launch(this, &record, &folder, start, opening, cx).await {
        Ok(launch) => launch,
        Err(error) => {
            if let Some(edit) = edit {
                let _ = edit
                    .opened
                    .send(EditOutcome::FailedBeforeRewind(error.to_string()))
                    .await;
                return Ok(());
            }
            return crate::thread::record_start_failure(this, thread, error, cx).await;
        }
    };
    let (events, received) = async_channel::unbounded();
    let (commands, sent) = async_channel::unbounded();
    let runtime = crate::workspace::runtime(this, cx)?;
    let protocol = launch.protocol;
    let connection = {
        let run_runtime = runtime.clone();
        runtime.spawn(async move {
            match protocol {
                kg_domain::ChatProtocol::Acp => {
                    client::run(launch, run_runtime, events, sent).await;
                }
                kg_domain::ChatProtocol::PiRpc => {
                    pi::run(launch, run_runtime, events, sent).await;
                }
            }
        })
    };
    let id = record.id.clone();
    let again = matches!(start, Start::Again);
    let consumer = {
        let this = this.clone();
        cx.spawn(async move |cx| {
            consume(&this, id, at, again, received, cx).await;
        })
    };
    this.update(cx, |workspace, cx| {
        crate::thread::terminal::begin_run(workspace, &record.id, Source::Acp, cx);
        let run = workspace.run_mut(&record.id);
        run.acp = Some(Acp {
            commands,
            raised: Vec::new(),
            files: None,
            note: false,
            edit,
            placed: std::collections::HashMap::new(),
            prompted: None,
            unplaced: None,
            _connection: connection,
        });
        run.acp_task = Some(consumer);
    })
    .map_err(closed)?;
    Ok(())
}

async fn stored(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    cx: &mut AsyncApp,
) -> Result<(Option<Conversation>, Option<ForkSource>)> {
    let database = crate::workspace::database(this, cx)?;
    let id = id.clone();
    database
        .call(move |store| Ok((store.conversation(&id)?, store.fork_from(&id)?)))
        .await
}

pub(super) async fn option(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    option: &str,
    value: &str,
    requester: Option<crate::Requester>,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    if !running(this, id, cx)? {
        return Err(OpError::Failed("the agent is not running".into()));
    }
    let offered = last_options(this, id, cx).await?;
    let chosen = offered
        .iter()
        .find(|offered| offered.id == option)
        .ok_or_else(|| OpError::Invalid(format!("the agent offers no option {option}")))?;
    if !chosen.offers(value) {
        return Err(OpError::Invalid(format!(
            "the agent offers no {value} for {option}"
        )));
    }
    if chosen.value == value {
        return Ok(OpResult::Done);
    }
    if requester.is_some() && chosen.is_mode() {
        let offered_name = chosen
            .values
            .iter()
            .find(|offered| offered.value == value)
            .map_or(value, |offered| offered.name.as_str());
        if kg_domain::ModeRisk::of(value, offered_name) {
            crate::workspace::approve(
                Some(id.clone()),
                requester,
                format!("Switch mode to “{offered_name}”?"),
                "Switch mode",
                cx,
            )
            .await?;
            if !running(this, id, cx)? {
                return Err(OpError::Failed("the agent is not running".into()));
            }
        }
    }
    send(
        this,
        id,
        AcpCommand::SetOption {
            option: option.to_owned(),
            value: value.to_owned(),
        },
        cx,
    )?;
    Ok(OpResult::Done)
}

pub(super) async fn cancel(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let thread = crate::thread::thread(this, id, cx)?;
    if crate::thread::link(this, id, cx)? != Link::Acp {
        return Err(OpError::Invalid(
            "this is a terminal thread; stop it instead".into(),
        ));
    }
    if !thread.read_with(cx, |thread, _| thread.turn.open()) {
        return Err(OpError::Invalid("the agent is not answering".into()));
    }
    send(this, id, AcpCommand::Cancel, cx)?;
    // The agent's approval goes the moment the person cancels; the agent's own prompt response
    // would otherwise leave the card up. A question the agent raised through `kg thread ask` is
    // not this connection's, so it stays.
    withdraw_questions(this, id, cx).await?;
    Ok(OpResult::Done)
}

fn running(this: &WeakEntity<Workspace>, id: &ThreadId, cx: &mut AsyncApp) -> Result<bool> {
    this.update(cx, |workspace, _| {
        workspace.runs.get(id).is_some_and(|run| run.acp.is_some())
    })
    .map_err(closed)
}

fn send(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    command: AcpCommand,
    cx: &mut AsyncApp,
) -> Result<()> {
    let sent = this
        .update(cx, |workspace, _| {
            workspace
                .runs
                .get(id)
                .and_then(|run| run.acp.as_ref())
                .is_some_and(|acp| acp.send(command))
        })
        .map_err(closed)?;
    if sent {
        Ok(())
    } else {
        Err(OpError::Invalid(NO_AGENT.into()))
    }
}

pub(crate) fn not_a_terminal() -> OpError {
    OpError::Invalid(NOT_A_TERMINAL.into())
}
