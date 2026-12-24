use std::cell::RefCell;
use std::future::Future;

use kg_core::RuntimeTask;
use kg_domain::{MessageOrigin, Op, PluginId, ThreadOp};
use serde::Deserialize;
use serde_json::{Number, Value};

use crate::host::PluginHostHandle;
use crate::module::{HostArguments, HostError, HostValue};
use crate::runtime::error_kind::UNLOADED;

thread_local! {
    static CURRENT: RefCell<Option<PluginHostHandle>> = const { RefCell::new(None) };
}

pub(crate) fn enter_app<R>(host: &PluginHostHandle, body: impl FnOnce() -> R) -> R {
    struct Reset(Option<PluginHostHandle>);
    impl Drop for Reset {
        fn drop(&mut self) {
            CURRENT.with(|slot| *slot.borrow_mut() = self.0.take());
        }
    }
    let previous = CURRENT.with(|slot| slot.borrow_mut().replace(host.clone()));
    let _reset = Reset(previous);
    body()
}

/// The plugin host of the script call in progress.
pub(crate) fn with_app<R>(f: impl FnOnce(&PluginHostHandle) -> R) -> Result<R, HostError> {
    let host = CURRENT.with(|slot| slot.borrow().clone());
    host.map(|host| f(&host))
        .ok_or_else(|| HostError::new("no kagan app context"))
}

/// Runs `task` on the host runtime and gives back its result, or says the plugin unloaded
/// before it finished.
pub(crate) fn awaited<T, F>(
    task: F,
    host: &PluginHostHandle,
) -> impl Future<Output = Result<T, HostError>> + Send + 'static + use<T, F>
where
    T: Send + 'static,
    F: Future<Output = T> + Send + 'static,
{
    let host = host.clone();
    async move {
        let (sender, receive) = async_channel::bounded(1);
        host.spawn(async move {
            // The plugin may have unloaded, so nobody may be waiting for the result.
            let _ = sender.send(task.await).await;
        })
        .detach();
        receive.recv().await.map_err(|_| HostError::new(UNLOADED))
    }
}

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

pub(crate) fn argument<T: for<'de> Deserialize<'de>>(
    args: &HostArguments,
    ix: usize,
) -> Result<T, HostError> {
    serde_json::from_value(from_host(args.value(ix)?)).map_err(error)
}

pub(crate) fn optional<T: for<'de> Deserialize<'de> + Default>(
    args: &HostArguments,
    ix: usize,
) -> Result<T, HostError> {
    args.get(ix).map_or_else(
        || Ok(T::default()),
        |value| serde_json::from_value(from_host(value)).map_err(error),
    )
}

pub(crate) fn error(error: impl std::fmt::Display) -> HostError {
    HostError::new(error.to_string())
}

pub(crate) fn to_host(value: Value) -> HostValue {
    value.into()
}

pub(crate) fn from_host(value: &HostValue) -> Value {
    match value {
        HostValue::Null | HostValue::Callback(_) => Value::Null,
        HostValue::Bool(flag) => Value::Bool(*flag),
        HostValue::Number(number) => number
            .to_string()
            .parse::<Number>()
            .map_or(Value::Null, Value::Number),
        HostValue::Str(text) => Value::String(text.clone()),
        HostValue::Bytes(bytes) => Value::Array(
            bytes
                .iter()
                .map(|byte| Value::from(u64::from(*byte)))
                .collect(),
        ),
        HostValue::Array(items) => Value::Array(items.iter().map(from_host).collect()),
        HostValue::Object(fields) => Value::Object(
            fields
                .iter()
                .map(|(key, value)| (key.clone(), from_host(value)))
                .collect(),
        ),
    }
}

pub(crate) fn byte(number: f64) -> Option<u8> {
    (number.is_finite() && number.fract() == 0.0 && (0.0..=255.0).contains(&number))
        .then(|| number.to_string().parse::<u8>().ok())
        .flatten()
}

pub(crate) fn bytes_from_items(items: &[HostValue], message: &str) -> Result<Vec<u8>, HostError> {
    items
        .iter()
        .map(|item| {
            item.as_number()
                .and_then(byte)
                .ok_or_else(|| HostError::new(message))
        })
        .collect()
}

pub(crate) fn spawn<T, E>(
    work: impl FnOnce() -> Result<T, E> + Send + 'static,
) -> Result<impl Future<Output = Result<T, E>> + Send, HostError>
where
    T: Send + Unpin + 'static,
    E: Send + Unpin + 'static,
{
    let task: RuntimeTask<Result<T, E>> = with_app(|host| host.spawn_blocking(work))?;
    Ok(task)
}
