use std::cell::{Cell, RefCell};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use gpui::{App, Entity};
use kg_core::Workspace;
use kg_domain::{MessageOrigin, Op, OpError, PluginId, ThreadOp};
use serde::Deserialize;
use serde_json::{Map, Number, Value};

use crate::manifest::{Area, Grant};
use crate::module::{HostArguments, HostError, HostModule, HostValue};
use crate::runtime::error_kind::UNLOADED;

pub(crate) struct Bound<'a> {
    pub grant: &'a Grant,
    pub root: &'a Path,
    pub read_roots: &'a [PathBuf],
    pub processes: &'a Entity<crate::process::Processes>,
    pub downloads: Arc<crate::downloads::Network>,
    pub watcher: &'a kg_watch::Watcher,
    pub watches: &'a crate::runtime::watch::Watches,
    pub sidecar: &'a crate::sidecar::Sidecar,
}

/// What `host.settings()` reads.
pub(crate) struct Values {
    pub settings: Rc<RefCell<Map<String, Value>>>,
    pub secrets: crate::secret::Store,
    /// The declared activity strip item, if the plugin has one.
    pub status: Option<crate::authoring::contributions::StatusContribution>,
}

pub(crate) enum Gate {
    Always,
    Area(Area),
    Downloads,
    Sidecar,
}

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
        let task = match op {
            Op::Thread(ThreadOp::Rename { id, title }) => Workspace::rename_once(id, title, cx),
            op => match origin {
                Some(origin) => Workspace::dispatch_with_origin(op, origin, cx),
                None => Workspace::dispatch(op, cx),
            },
        };
        awaited(task, cx)
    })?;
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

pub(crate) fn modules(
    id: &PluginId,
    values: Values,
    jobs: &Rc<crate::jobs::Jobs>,
    bound: Option<&Bound<'_>>,
    data: &Path,
) -> Vec<(Gate, HostModule)> {
    let process = match bound {
        Some(bound) => crate::process::module(bound.processes, bound.grant, bound.root, data),
        None => HostModule::new("kagan/process").declarations(crate::process::DECLARATIONS),
    };
    let downloads = match bound {
        Some(bound) => {
            crate::downloads::module(&bound.downloads, bound.grant, data, id, &values.secrets)
        }
        None => HostModule::new("kagan/downloads").declarations(crate::downloads::DECLARATIONS),
    };
    let sidecar = match bound {
        Some(bound) => crate::sidecar::module(bound.sidecar),
        None => HostModule::new("kagan/sidecar").declarations(crate::sidecar::DECLARATIONS),
    };
    let files = crate::files::module(
        bound.map(|bound| bound.read_roots),
        bound.map(|bound| (bound.watcher, bound.watches)),
        id,
        &values.secrets,
        data,
    );
    let status = values.status.clone();
    let secrets = values.secrets.clone();
    let filesystem = crate::fs::module(id, &secrets, data, bound);
    vec![
        (Gate::Always, jobs.module()),
        (Gate::Always, crate::page::module(id)),
        (
            Gate::Always,
            crate::ui_host::extend(host(id, values), id, status.as_ref(), &secrets),
        ),
        (Gate::Always, filesystem),
        (Gate::Always, files),
        (Gate::Area(Area::Process), process),
        (Gate::Downloads, downloads),
        (Gate::Sidecar, sidecar),
        (Gate::Area(Area::Threads), crate::threads::module(id)),
        (Gate::Area(Area::Chat), crate::chat::module(id)),
        (
            Gate::Area(Area::Database),
            crate::database::module(&data.join("database.sqlite3")),
        ),
        (Gate::Area(Area::Browser), crate::browser::module()),
        (Gate::Area(Area::Programs), crate::programs::module(data)),
    ]
}

/// `kagan/host`, always granted.
pub(crate) fn host(id: &PluginId, values: Values) -> HostModule {
    let named = id.0.clone();
    let (logged, read, caller) = (id.clone(), id.clone(), id.clone());
    let Values {
        settings, secrets, ..
    } = values;
    let hidden = secrets.clone();
    HostModule::new("kagan/host")
        .declarations(
            "export function pluginId(): string;\n\
             export function log(level: \"debug\" | \"info\" | \"warn\" | \"error\", message: string): void;\n\
             /** Each declared setting by key. A `secret` setting is its text, or null until a person sets it. */\n\
             export function settings(): Record<string, unknown>;\n\
             /** Runs `name`, which another plugin lists in its `exports`, and resolves to its reply. */\n\
             export function call(plugin: string, name: string, input?: unknown): Promise<unknown>;",
        )
        .async_function("call", move |arguments| {
            crate::call::call(arguments, &caller)
        })
        .function("pluginId", move |_| Ok(named.as_str().into()))
        .function("log", move |arguments| {
            write_log(&hidden, &logged, arguments)
        })
        .function("settings", move |_| {
            let mut values = settings.borrow().clone();
            for (key, secret) in secrets.texts(&read) {
                values.insert(key, secret.into());
            }
            Ok(to_host(Value::Object(values)))
        })
}

fn write_log(
    secrets: &crate::secret::Store,
    plugin: &PluginId,
    arguments: &HostArguments,
) -> Result<HostValue, HostError> {
    let level: crate::Level = arguments
        .string(0)?
        .parse()
        .map_err(|error: OpError| HostError::new(error.to_string()))?;
    secrets
        .log(plugin, level, arguments.string(1)?)
        .map_err(|error| HostError::new(error.to_string()))?;
    Ok(HostValue::Null)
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
