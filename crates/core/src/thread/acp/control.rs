use kg_domain::{Link, OpError, OpResult, ThreadId};

use crate::host::database::Result;
use crate::workspace::WorkspaceHandle;

use super::link::AcpCommand;

pub(super) const NO_AGENT: &str = "the agent is not running; start the thread again";

pub(super) fn running(handle: &WorkspaceHandle, id: &ThreadId) -> Result<bool> {
    handle.update(|workspace, _| workspace.runs.get(id).is_some_and(|run| run.acp.is_some()))
}

pub(super) fn send(handle: &WorkspaceHandle, id: &ThreadId, command: AcpCommand) -> Result<()> {
    let sent = handle.update(|workspace, _| {
        workspace
            .runs
            .get(id)
            .and_then(|run| run.acp.as_ref())
            .is_some_and(|acp| acp.send(command))
    })?;
    if sent {
        Ok(())
    } else {
        Err(OpError::Invalid(NO_AGENT.into()))
    }
}

pub(super) fn ready(handle: &WorkspaceHandle, id: &ThreadId) -> Result<()> {
    let open = handle.update(|workspace, _| {
        workspace
            .runs
            .get(id)
            .and_then(|run| run.acp.as_ref())
            .is_some_and(|acp| !acp.commands.is_closed())
    })?;
    if open {
        Ok(())
    } else {
        Err(OpError::Invalid(NO_AGENT.into()))
    }
}

pub(in crate::thread) async fn cancel(handle: &WorkspaceHandle, id: &ThreadId) -> Result<OpResult> {
    if handle.link(id)? != Link::Acp {
        return Err(OpError::Invalid(
            "this is a terminal thread; stop it instead".into(),
        ));
    }
    if !handle.read_thread(id, |thread| thread.turn.open())? {
        return Err(OpError::Invalid("the agent is not answering".into()));
    }
    send(handle, id, AcpCommand::Cancel)?;
    // The agent's approval goes the moment the person cancels; the agent's own prompt response
    // would otherwise leave the card up. A question the agent raised through `kg thread ask` is
    // not this connection's, so it stays.
    withdraw_questions(handle, id).await?;
    Ok(OpResult::Done)
}

pub(super) async fn withdraw_questions(handle: &WorkspaceHandle, id: &ThreadId) -> Result<()> {
    let raised = handle.update(|workspace, _| {
        let open: std::collections::BTreeSet<_> = workspace.pending.keys().cloned().collect();
        workspace
            .runs
            .get_mut(id)
            .and_then(|run| run.acp.as_mut())
            .map_or_default(|acp| std::mem::take(&mut acp.raised))
            .into_iter()
            .filter(|raised| open.contains(&raised.id))
            .collect::<Vec<_>>()
    })?;
    for raised in raised {
        handle.withdraw(raised).await?;
    }
    Ok(())
}
