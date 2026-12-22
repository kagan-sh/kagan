use gpui::{AsyncApp, WeakEntity};
use kg_domain::{EventKind, OpResult, ThreadId, ThreadStatus, TurnOutcome};

use kg_terminal::Exit;

use crate::Workspace;
use crate::common::closed;
use crate::host::database::Result;
use crate::thread::StopReason;
use crate::thread::status::{settle, status};
use crate::thread::terminal::done;
use crate::thread::turn_state::Signal;

pub(crate) fn stopped(reason: StopReason) -> End {
    End {
        turn: (reason != StopReason::Quit).then_some((TurnOutcome::Interrupted, None)),
        events: vec![EventKind::Stopped, EventKind::Idle],
        status: ThreadStatus::Idle,
    }
}

pub(crate) struct End {
    pub(crate) turn: Option<(TurnOutcome, Option<String>)>,
    pub(crate) events: Vec<EventKind>,
    pub(crate) status: ThreadStatus,
}

pub(crate) async fn ended(
    this: &WeakEntity<Workspace>,
    id: ThreadId,
    end: End,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let Ok(thread) = crate::workspace::thread(this, &id, cx) else {
        return Ok(OpResult::Done);
    };
    let (current, turn_open) =
        thread.read_with(cx, |thread, _| (thread.record.status, thread.turn.open()));
    // An agent can end before it names its session, while the thread is still Starting; a
    // terminal is Active before its watcher can report an exit.
    if !matches!(
        current,
        ThreadStatus::Starting | ThreadStatus::Active | ThreadStatus::Stopping
    ) {
        return Ok(OpResult::Done);
    }
    let now = crate::workspace::runtime(this, cx)?.now();
    thread.update(cx, |thread, _| thread.turn.apply(Signal::Ended, now));
    this.update(cx, |workspace, _| workspace.watch.wake())
        .map_err(closed)?;
    settle(this, &thread, cx).await?;
    let mut kinds = end.events;
    if turn_open && let Some((outcome, error)) = end.turn {
        kinds.insert(0, EventKind::TurnEnded { outcome, error });
    }
    Workspace::events(this, id, kinds, cx).await?;
    status(this, &thread, end.status, cx).await?;
    if end.status == ThreadStatus::Idle {
        done(this, &thread, cx).await?;
    }
    Ok(OpResult::Done)
}

pub(crate) fn exit_end(exit: Option<Exit>, reason: Option<String>) -> End {
    let Some(exit) = exit else {
        let error = reason.unwrap_or_else(|| "the program ended without an exit code".into());
        return End {
            turn: Some((TurnOutcome::Failed, Some(error.clone()))),
            events: vec![EventKind::Failed { error: Some(error) }],
            status: ThreadStatus::Error,
        };
    };
    let (code, signal) = match exit {
        Exit::Code(code) => (Some(code), None),
        Exit::Signal(signal) => (None, Some(signal)),
    };
    let exited = EventKind::Exited { code, signal };
    if exit == Exit::Code(0) && reason.is_none() {
        return End {
            turn: Some((TurnOutcome::Completed, None)),
            events: vec![exited, EventKind::Idle],
            status: ThreadStatus::Idle,
        };
    }
    let default = match exit {
        Exit::Code(code) => format!("the program exited with code {code}"),
        Exit::Signal(signal) => format!("the program was ended by signal {signal}"),
    };
    let error = match reason {
        Some(reason) => format!("{default}\n{reason}"),
        None => default,
    };
    End {
        turn: Some((TurnOutcome::Failed, Some(error.clone()))),
        events: vec![exited, EventKind::Failed { error: Some(error) }],
        status: ThreadStatus::Error,
    }
}
