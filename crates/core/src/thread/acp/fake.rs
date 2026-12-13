//! A connection that takes prompts and drops them, so a window test passes the busy gate.

use gpui_kit::{AppContext as _, Context};

use super::Acp;
use super::client::AcpCommand;
use crate::Workspace;

pub(crate) fn connect(cx: &mut Context<Workspace>) -> Acp {
    let (commands, prompts) = async_channel::unbounded::<AcpCommand>();
    let connection = cx.background_spawn(async move { while prompts.recv().await.is_ok() {} });
    Acp {
        commands,
        raised: Vec::new(),
        files: Some(super::client::FileSupport {
            images: true,
            embedded: true,
        }),
        note: false,
        edit: None,
        placed: std::collections::HashMap::new(),
        prompted: None,
        unplaced: None,
        _connection: connection,
    }
}
