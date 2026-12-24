use gpui::{AsyncApp, Entity, WeakEntity};
use kg_domain::{MessageOrigin, OpError, OpResult, ThreadId};

use crate::host::database::Result;
use crate::thread::acp::ops::start as acp_start;
use crate::thread::acp::prompt::prompt as acp_prompt;
use crate::thread::agent;
use crate::thread::lookup::link;
use crate::thread::state::Open;
use crate::thread::terminal;
use crate::workspace::core::Workspace;
use crate::workspace::entity::Thread;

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
        return acp_prompt(this, id, text, Vec::new(), origin, cx).await;
    }
    terminal::send(this, id.clone(), text, origin, cx).await
}

pub(crate) async fn start_program(
    this: &WeakEntity<Workspace>,
    thread: &Entity<Thread>,
    start: agent::Start,
    cx: &mut AsyncApp,
) -> Result<()> {
    let id = thread.read_with(cx, |thread, _| thread.record.id.clone());
    if link(this, &id, cx)? == kg_domain::Link::Acp {
        return acp_start(this, thread, start, Open::Stored, cx).await;
    }
    terminal::start(this, thread, start, cx).await
}
