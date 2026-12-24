use kg_domain::{MessageOrigin, OpError, OpResult, ThreadId, ThreadOp};

use crate::host::database::Result;
use crate::workspace::WorkspaceHandle;

use super::{acp, terminal};

pub(crate) async fn type_text(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    text: &str,
    origin: Option<MessageOrigin>,
) -> Result<OpResult> {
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
    if handle.link(id)? == kg_domain::Link::Acp {
        return acp::prompt(handle, id, text, Vec::new(), origin).await;
    }
    terminal::send(handle, id.clone(), text, origin).await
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
            } => acp::prompt(handle, &id, text, attachments.clone(), origin).await,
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
    terminal::run(handle, &id, terminal, op)
}
