use gpui::{AsyncApp, Entity, WeakEntity};
use kg_domain::{Conversation, ForkSource, Link, OpError, OpResult, ThreadId};

use crate::host::database::Result;
use crate::thread::agent::Start;
use crate::thread::state::{Acp, AcpCommand, EditOutcome, Open};
use crate::thread::turn_state::Source;
use crate::workspace::clock::closed;
use crate::workspace::core::Workspace;
use crate::workspace::entity::Thread;

use super::client::{self, Opening};
use super::consume::consume;
use super::end::withdraw_questions;
use super::launch;
use super::option::last_options;
use super::pi;
use super::send::{running, send};

pub(crate) async fn start(
    this: &WeakEntity<Workspace>,
    thread: &Entity<Thread>,
    start: Start,
    open: Open,
    cx: &mut AsyncApp,
) -> Result<()> {
    let record = thread.read_with(cx, |thread, _| thread.record.clone());
    let folder = crate::thread::lookup::thread_folder(this, thread, cx)?;
    crate::workspace::core::hold(this, crate::workspace::core::Hold::Start, cx).await;
    // Taken before the program starts, so what it begins in that moment counts as after the start.
    let at = crate::workspace::clock::time(this, cx)?;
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
            return crate::thread::failure::record_start_failure(this, thread, error, cx).await;
        }
    };
    let (events, received) = async_channel::unbounded();
    let (commands, sent) = async_channel::unbounded();
    let runtime = crate::workspace::clock::runtime(this, cx)?;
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
    let database = crate::workspace::clock::database(this, cx)?;
    let id = id.clone();
    database
        .call(move |store| Ok((store.conversation(&id)?, store.fork_from(&id)?)))
        .await
}

pub(crate) async fn option(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    option: &str,
    value: &str,
    requester: Option<crate::workspace::waiting::Requester>,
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
            crate::workspace::questions::approve(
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

pub(crate) async fn cancel(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let thread = crate::thread::lookup::thread(this, id, cx)?;
    if crate::thread::lookup::link(this, id, cx)? != Link::Acp {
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
