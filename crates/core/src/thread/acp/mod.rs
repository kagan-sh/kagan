use kg_domain::{Conversation, ForkSource, OpError, OpResult, ThreadId};

use crate::host::database::Result;
use crate::thread::conversation::Start;
use crate::thread::turn_state::Source;
use crate::workspace::WorkspaceHandle;

mod active;
pub(super) mod adapter;
mod attach;
mod client;
pub(super) mod command;
mod consume;
mod control;
mod cursor;
mod end;
mod event;
#[cfg(any(test, feature = "test"))]
pub(crate) mod fake;
mod guard;
mod launch;
mod link;
mod map;
mod mention;
mod option;
mod permission;
mod pi;
mod prompt;
mod proto;
mod seen;
mod session;
mod start;
mod startup;
mod transport;
mod wire;

#[cfg(test)]
#[path = "acp_test.rs"]
mod tests;

pub(crate) use consume::ChunkStatus;
use consume::consume;
pub(super) use control::cancel;
use control::{running, send};
use event::AcpEvent;
use link::AcpCommand;
pub(crate) use link::{Acp, Edit, EditOutcome};
pub(crate) use option::last_options;
pub(super) use prompt::prompt;
pub(crate) use prompt::queued_prompt;
use start::Opening;

const NOT_A_TERMINAL: &str =
    "this is an ACP thread, not a terminal; read the transcript with kg thread events";

pub(crate) enum Open {
    Stored,
    Edit(Edit),
}

pub(super) async fn start(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    start: Start,
    open: Open,
) -> Result<()> {
    let record = handle.read_thread(id, |thread| thread.record.clone())?;
    let folder = handle.thread_folder(id)?;
    let stops = match &open {
        Open::Stored => handle.update(|workspace, _| workspace.run_mut(id).stops)?,
        Open::Edit(edit) => edit.stops,
    };
    let wanted = |workspace: &mut crate::Workspace| {
        workspace
            .threads
            .get(id)
            .is_some_and(|thread| thread.record.status == kg_domain::ThreadStatus::Starting)
            && workspace.run_mut(id).stops == stops
    };
    handle.hold(crate::workspace::Hold::Start).await;
    // Taken before the program starts, so what it begins in that moment counts as after the start.
    let at = handle.time()?;
    let (opening, edit) = opening(handle, &record.id, open).await?;
    let launch = match launch::launch(handle, &record, &folder, start, opening).await {
        Ok(launch) => launch,
        Err(error) => {
            if !handle.update(|workspace, _| wanted(workspace))? {
                return Ok(());
            }
            if let Some(edit) = edit {
                let _ = edit
                    .opened
                    .send(EditOutcome::FailedBeforeRewind(error.to_string()))
                    .await;
                return Ok(());
            }
            return crate::thread::status::record_start_failure(handle, id, error).await;
        }
    };
    let (events, received) = async_channel::bounded::<AcpEvent>(transport::QUEUE_BACKLOG);
    let (commands, sent) = async_channel::unbounded();
    let (stop, stopping) = async_channel::bounded(1);
    let chunk_status = std::sync::Arc::new(ChunkStatus::default());
    let status = std::sync::Arc::clone(&chunk_status);
    let runtime = handle.runtime()?;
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
    let reader = record.id.clone();
    let again = matches!(start, Start::Again);
    let consumer = handle.spawn(move |handle| async move {
        consume(&handle, reader, at, again, received, stopping, status).await;
    });
    handle.update(|workspace, cx| {
        if !wanted(workspace) {
            return;
        }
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
            _stop: stop,
            _connection: connection,
        });
        run.acp_task = Some(consumer);
        run.chunk_status = Some(chunk_status);
    })?;
    Ok(())
}

async fn opening(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    open: Open,
) -> Result<(Opening, Option<Edit>)> {
    let (conversation, fork_from) = stored(handle, id).await?;
    Ok(match open {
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
    })
}

async fn stored(
    handle: &WorkspaceHandle,
    id: &ThreadId,
) -> Result<(Option<Conversation>, Option<ForkSource>)> {
    let database = handle.database()?;
    let id = id.clone();
    database
        .call(move |store| Ok((store.conversation(&id)?, store.fork_from(&id)?)))
        .await
}

pub(super) async fn option(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    option: &str,
    value: &str,
    requester: Option<crate::Requester>,
) -> Result<OpResult> {
    if !running(handle, id)? {
        return Err(OpError::Failed("the agent is not running".into()));
    }
    let offered = last_options(handle, id).await?;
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
            handle
                .approve(
                    Some(id.clone()),
                    requester,
                    format!("Switch mode to “{offered_name}”?"),
                    "Switch mode",
                )
                .await?;
            if !running(handle, id)? {
                return Err(OpError::Failed("the agent is not running".into()));
            }
        }
    }
    send(
        handle,
        id,
        AcpCommand::SetOption {
            option: option.to_owned(),
            value: value.to_owned(),
        },
    )?;
    Ok(OpResult::Done)
}

pub(crate) fn not_a_terminal() -> OpError {
    OpError::Invalid(NOT_A_TERMINAL.into())
}
