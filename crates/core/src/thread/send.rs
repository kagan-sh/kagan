use kg_domain::{MessageOrigin, OpError, OpResult, ThreadId, ThreadOp};
use tokio::sync::OwnedMutexGuard;

use crate::host::database::Result;
use crate::workspace::WorkspaceHandle;

use super::{acp, queue, resting, terminal};

pub(super) async fn wake_ready(
    handle: &WorkspaceHandle,
    id: &ThreadId,
) -> Result<OwnedMutexGuard<()>> {
    let order = handle.read_thread(id, |thread| thread.sends.clone())?;
    let guard = order.lock_owned().await;
    if resting::wake(handle, id).await? == resting::Wake::Started
        && handle.link(id)? == kg_domain::Link::Terminal
    {
        terminal::ready(handle, id).await?;
    }
    Ok(guard)
}

async fn prompt(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    text: &str,
    attachments: Vec<kg_domain::Attachment>,
    origin: Option<MessageOrigin>,
) -> Result<OpResult> {
    if resting::is_resting(handle, id)? {
        let _gate = resting::gate(handle, id).await?;
        if resting::is_resting(handle, id)? {
            if text.trim().is_empty() && attachments.is_empty() {
                return Err(OpError::Invalid("type a prompt".into()));
            }
            let (number, done) =
                queue::hold_saved(handle, id, text.to_owned(), attachments, origin).await?;
            queue::begin_drain(handle, id);
            if let Err(error) = resting::start_again_cleared(handle, id).await {
                queue::discard(handle, id, number).await?;
                return Err(error);
            }
            return Ok(done);
        }
    }
    acp::prompt(handle, id, text, attachments, origin).await
}

pub(crate) async fn steer(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    text: Option<String>,
    attachments: Vec<kg_domain::Attachment>,
    message: Option<u64>,
) -> Result<OpResult> {
    queue::chat(handle, id)?;
    let open = handle.read_thread(id, |thread| thread.turn.open())?;
    if !open && !queue::draining(handle, id) {
        return match (text, message) {
            (Some(text), _) => prompt(handle, id, &text, attachments, None).await,
            (None, Some(message)) => {
                let (at, row) = queue::take_for_send(handle, id, message)?;
                queue::send_row(handle, id, at, row).await
            }
            (None, None) => Err(nothing_to_steer()),
        };
    }
    match (text, message) {
        (Some(text), _) => _ = queue::hold(handle, id, text, attachments, None, queue::At::Front)?,
        (None, Some(message)) => queue::promote(handle, id, message)?,
        (None, None) => return Err(nothing_to_steer()),
    }
    queue::save(handle, id).await?;
    queue::changed(handle, id)?;
    if open && acp::cancel(handle, id).await.is_err() {
        queue::drain(handle, id).await;
    }
    Ok(OpResult::Text(if open {
        "Steering: the reply is cancelled and this message sends next.".into()
    } else {
        "Steering: this message sends next.".into()
    }))
}

fn nothing_to_steer() -> OpError {
    OpError::Invalid("steer needs text or a waiting message".into())
}

fn check_text(text: &str) -> Result<()> {
    if text.is_empty() {
        return Err(OpError::Invalid("send needs text".into()));
    }
    if text.len() > kg_domain::TEXT_MAX {
        return Err(OpError::Invalid(format!(
            "send is {} bytes; the cap is {} MiB",
            text.len(),
            kg_domain::TEXT_MAX >> 20
        )));
    }
    Ok(())
}

pub(super) fn busy(workspace: &crate::Workspace, id: &ThreadId) -> bool {
    workspace
        .thread(id)
        .is_some_and(|thread| thread.busy() || thread.turn.open())
        || workspace
            .runs
            .get(id)
            .is_some_and(|run| run.queue.draining())
}

pub(crate) async fn type_text(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    text: &str,
    origin: Option<MessageOrigin>,
) -> Result<OpResult> {
    check_text(text)?;
    if handle.link(id)? == kg_domain::Link::Acp {
        return prompt(handle, id, text, Vec::new(), origin).await;
    }
    let _order = wake_ready(handle, id).await?;
    terminal::send(handle, id.clone(), text, origin).await
}

pub(crate) async fn send_if_idle(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    text: &str,
    queue_if_busy: bool,
    origin: Option<MessageOrigin>,
) -> Result<OpResult> {
    check_text(text)?;
    if handle.link(id)? == kg_domain::Link::Acp {
        if resting::is_resting(handle, id)? {
            let result = prompt(handle, id, text, Vec::new(), origin).await?;
            let queued = matches!(result, OpResult::Text(_));
            return Ok(OpResult::SendIfIdle {
                sent: !queued,
                queued,
                reason: None,
            });
        }
        let sends = handle.read_thread(id, |thread| thread.sends.clone())?;
        let order = sends.lock_owned().await;
        acp::check_prompt(handle, id, text, &[])?;
        match queue::enqueue_if_busy(handle, id, text.to_owned(), origin.clone(), queue_if_busy)? {
            queue::Enqueue::Busy => Ok(OpResult::SendIfIdle {
                sent: false,
                queued: false,
                reason: Some("busy".into()),
            }),
            queue::Enqueue::Queued => {
                queue::save(handle, id).await?;
                queue::changed(handle, id)?;
                Ok(OpResult::SendIfIdle {
                    sent: false,
                    queued: true,
                    reason: None,
                })
            }
            queue::Enqueue::Idle => {
                acp::prompt_idle_locked(handle, id, text, origin, order).await?;
                Ok(OpResult::SendIfIdle {
                    sent: true,
                    queued: false,
                    reason: None,
                })
            }
        }
    } else {
        let _order = wake_ready(handle, id).await?;
        if terminal::send_if_idle(handle, id.clone(), text, origin)
            .await?
            .is_some()
        {
            Ok(OpResult::SendIfIdle {
                sent: true,
                queued: false,
                reason: None,
            })
        } else {
            Ok(OpResult::SendIfIdle {
                sent: false,
                queued: false,
                reason: Some("busy".into()),
            })
        }
    }
}

pub(super) async fn terminal_op(
    handle: &WorkspaceHandle,
    op: ThreadOp,
    origin: Option<MessageOrigin>,
) -> Result<OpResult> {
    let (id, terminal) = match &op {
        ThreadOp::Input { id, terminal, .. }
        | ThreadOp::Resize { id, terminal, .. }
        | ThreadOp::Screen { id, terminal, .. }
        | ThreadOp::Scroll { id, terminal, .. }
        | ThreadOp::Select { id, terminal, .. }
        | ThreadOp::Copy { id, terminal }
        | ThreadOp::Paste { id, terminal, .. }
        | ThreadOp::Report { id, terminal, .. } => (id.clone(), *terminal),
        _ => return Err(OpError::Invalid("not a terminal operation".into())),
    };
    if terminal.is_none() && handle.link(&id)? == kg_domain::Link::Acp {
        return match &op {
            ThreadOp::Input {
                text, attachments, ..
            } => prompt(handle, &id, text, attachments.clone(), origin).await,
            _ => Err(acp::not_a_terminal()),
        };
    }
    if let ThreadOp::Input { attachments, .. } = &op
        && !attachments.is_empty()
    {
        return Err(OpError::Invalid(
            "files ride an agent prompt; a terminal thread takes text only".into(),
        ));
    }
    let wakes =
        terminal.is_none() && matches!(&op, ThreadOp::Input { .. } | ThreadOp::Paste { .. });
    let _order = if wakes {
        Some(wake_ready(handle, &id).await?)
    } else {
        None
    };
    terminal::run(handle, &id, terminal, op)
}
