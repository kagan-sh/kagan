//! A connection that takes prompts and drops them, so a window test passes the busy gate.

use crate::runtime::Runtime;

use super::Acp;
use super::link::AcpCommand;

pub(crate) fn connect(runtime: &Runtime) -> Acp {
    let (commands, prompts) = async_channel::unbounded::<AcpCommand>();
    let (stop, _) = async_channel::bounded(1);
    let connection = runtime.spawn(async move { while prompts.recv().await.is_ok() {} });
    Acp {
        commands,
        raised: Vec::new(),
        files: Some(super::link::FileSupport {
            images: true,
            embedded: true,
        }),
        note: false,
        edit: None,
        placed: std::collections::HashMap::new(),
        prompted: None,
        _stop: stop,
        _connection: connection,
    }
}
