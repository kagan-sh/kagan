use std::future::Future;

use kg_domain::{MessageOrigin, Op, PluginId, ThreadOp};

use crate::module::{HostError, HostValue};
use crate::runtime::area::{error, to_host};
use crate::runtime::context::with_app;
use crate::runtime::tasks::awaited;

pub(crate) fn dispatch(
    op: Op,
) -> Result<impl Future<Output = Result<HostValue, HostError>> + Send + use<>, HostError> {
    dispatch_in(op, None)
}

pub(crate) fn dispatch_plugin(
    op: Op,
    plugin: &PluginId,
) -> Result<impl Future<Output = Result<HostValue, HostError>> + Send + use<>, HostError> {
    dispatch_in(
        op,
        Some(MessageOrigin::Plugin {
            plugin_id: plugin.clone(),
            user_gesture: false,
        }),
    )
}

fn dispatch_in(
    op: Op,
    origin: Option<MessageOrigin>,
) -> Result<impl Future<Output = Result<HostValue, HostError>> + Send + use<>, HostError> {
    let result = with_app(|host| {
        let workspace = host.workspace();
        let task = match op {
            Op::Thread(ThreadOp::Rename { id, title }) => workspace.rename_once(id, title),
            op => match origin {
                Some(origin) => workspace.dispatch_with_origin(op, origin),
                None => workspace.dispatch(op),
            },
        };
        Ok::<_, HostError>(awaited(task, host))
    })??;
    Ok(async move {
        let result = result.await?.map_err(error)?;
        crate::threads::shown(result).map(to_host).map_err(error)
    })
}
