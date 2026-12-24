use std::cell::Cell;
use std::future::Future;

use gpui::App;
use kg_domain::{MessageOrigin, Op, PluginId, ThreadOp};
use serde::Deserialize;
use serde_json::{Number, Value};

use crate::module::{HostArguments, HostError, HostValue};
use crate::runtime::error_kind::UNLOADED;

thread_local! {
    static CURRENT_APP: Cell<*mut App> = const { Cell::new(std::ptr::null_mut()) };
    static APP_BORROWED: Cell<bool> = const { Cell::new(false) };
}

pub(crate) fn enter_app<R>(cx: &mut App, body: impl FnOnce() -> R) -> R {
    struct Reset(*mut App);
    impl Drop for Reset {
        fn drop(&mut self) {
            CURRENT_APP.with(|slot| slot.set(self.0));
        }
    }
    let previous = CURRENT_APP.with(|slot| slot.replace(cx));
    let _reset = Reset(previous);
    body()
}

/// The app of the script call in progress.
pub(crate) fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Result<R, HostError> {
    struct Release;
    impl Drop for Release {
        fn drop(&mut self) {
            APP_BORROWED.with(|slot| slot.set(false));
        }
    }
    let pointer = CURRENT_APP.with(Cell::get);
    if pointer.is_null() || APP_BORROWED.with(|slot| slot.replace(true)) {
        return Err(HostError::new("no kagan app context"));
    }
    let _release = Release;
    // SAFETY: `enter_app` set the pointer on this thread and keeps it alive for the call.
    Ok(f(unsafe { &mut *pointer }))
}

/// Runs `task` on the app's executor and gives back its result, or says the plugin unloaded
/// before it finished.
pub(crate) fn awaited<T: Send + 'static, F: Future<Output = T> + 'static>(
    task: F,
    cx: &mut App,
) -> impl Future<Output = Result<T, HostError>> + Send + use<T, F> {
    let (sender, receive) = async_channel::bounded(1);
    cx.spawn(async move |_| {
        // The plugin may have unloaded, so nobody may be waiting for the result.
        let _ = sender.send(task.await).await;
    })
    .detach();
    async move { receive.recv().await.map_err(|_| HostError::new(UNLOADED)) }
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
    let result = with_app(|cx| {
        let workspace = crate::runtime::workspace(cx)
            .ok_or_else(|| HostError::new("the plugin host is unavailable"))?;
        let task = match op {
            Op::Thread(ThreadOp::Rename { id, title }) => workspace.rename_once(id, title),
            op => match origin {
                Some(origin) => workspace.dispatch_with_origin(op, origin),
                None => workspace.dispatch(op),
            },
        };
        Ok::<_, HostError>(awaited(task, cx))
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
    let task = with_app(|cx| crate::runtime::app_runtime(cx).spawn_blocking(work))?;
    Ok(task)
}
