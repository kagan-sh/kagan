use gpui::{AsyncApp, WeakEntity};
use kg_domain::{MessageOrigin, OpError, OpResult, ThreadId, ThreadOp};

use crate::Workspace;
use crate::host::database::Result;
use crate::workspace::link;

use super::{acp, terminal};

pub(crate) async fn type_text(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    text: &str,
    origin: Option<MessageOrigin>,
    cx: &mut AsyncApp,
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
    if link(this, id, cx)? == kg_domain::Link::Acp {
        return acp::prompt(this, id, text, Vec::new(), origin, cx).await;
    }
    terminal::send(this, id.clone(), text, origin, cx).await
}

pub(super) async fn terminal_op(
    this: &WeakEntity<Workspace>,
    op: ThreadOp,
    origin: Option<MessageOrigin>,
    cx: &mut AsyncApp,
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
    if terminal.is_none() && link(this, &id, cx)? == kg_domain::Link::Acp {
        return match &op {
            ThreadOp::Input {
                text, attachments, ..
            } => acp::prompt(this, &id, text, attachments.clone(), origin, cx).await,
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
    terminal::run(this, &id, terminal, op, cx)
}
