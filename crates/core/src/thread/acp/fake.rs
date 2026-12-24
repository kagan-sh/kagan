//! A connection that takes prompts and drops them, so a window test passes the busy gate.

use crate::runtime::Runtime;

use super::client::AcpCommand;
use crate::thread::state::Acp;

pub(crate) fn connect(runtime: &Runtime) -> Acp {
    let (commands, prompts) = async_channel::unbounded::<AcpCommand>();
    let connection = runtime.spawn(async move { while prompts.recv().await.is_ok() {} });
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
