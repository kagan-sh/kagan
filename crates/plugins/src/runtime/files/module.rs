use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::area::to_host;
use crate::module::{HostArguments, HostError, HostModule, HostValue};
use crate::runtime::error_kind::UNLOADED;
use crate::runtime::tasks::spawn;

use super::{Error, list_dir, open_roots, read_at};

const MAX_BYTES: u64 = 1024 * 1024;

const DECLARATIONS: &str = "export function read(path: string, options: { offset: number; maxBytes: number }): Promise<{ text: string; next: number; size: number }>;\nexport function list(dir: string): Promise<{ path: string; size: number; modifiedMs: number }[]>;\nexport function watch(path: string): Promise<void>;\nexport function unwatch(path: string): void;\nexport function changed(): Promise<string[]>;";

pub(crate) fn module(
    roots: Option<&[PathBuf]>,
    watch: Option<(&kg_watch::Watcher, &crate::runtime::watch::Watches)>,
    id: &kg_domain::PluginId,
    secrets: &crate::secret::Store,
    data: &Path,
) -> HostModule {
    let module = HostModule::new("kagan/files").declarations(DECLARATIONS);
    let Some(roots) = roots else {
        return module;
    };
    let id = id.clone();
    let secrets = secrets.clone();
    let held = Arc::new(open_roots(roots, |error| {
        secrets.note(&id, crate::log::Level::Error, &error.to_string());
    }));
    let read_roots = Arc::clone(&held);
    let list_roots = Arc::clone(&held);
    let module = module
        .async_function("read", move |arguments| {
            let path = arguments.string(0)?.to_owned();
            let (offset, max_bytes) = range(arguments)?;
            let roots = Arc::clone(&read_roots);
            let task = spawn(move || read_at(&roots, Path::new(&path), offset, max_bytes))?;
            Ok(async move {
                task.await
                    .map(to_host)
                    .map_err(|error| HostError::new(error.to_string()))
            })
        })
        .async_function("list", move |arguments| {
            let path = arguments.string(0)?.to_owned();
            let roots = Arc::clone(&list_roots);
            let task = spawn(move || list_dir(&roots, Path::new(&path)))?;
            Ok(async move {
                task.await
                    .map(to_host)
                    .map_err(|error| HostError::new(error.to_string()))
            })
        });
    match watch {
        Some((source, registry)) => {
            let watch_roots = Arc::clone(&held);
            let watch_source = source.clone();
            let watch_registry = registry.clone();
            let watch_data = data.to_path_buf();
            let module = module.async_function("watch", move |arguments| {
                let path = arguments.string(0)?.to_owned();
                let roots = Arc::clone(&watch_roots);
                let source = watch_source.clone();
                let registry = watch_registry.clone();
                let data = watch_data.clone();
                let task = spawn(move || -> Result<_, Error> {
                    registry.watch(&source, &roots, &data, &path)?;
                    Ok(serde_json::Value::Null)
                })?;
                Ok(async move {
                    task.await
                        .map(to_host)
                        .map_err(|error| HostError::new(error.to_string()))
                })
            });
            let unwatch_source = source.clone();
            let unwatch_registry = registry.clone();
            let module = module.function("unwatch", move |arguments| {
                let path = arguments.string(0)?;
                unwatch_registry.unwatch(&unwatch_source, path);
                Ok(HostValue::Null)
            });
            let changed_registry = registry.clone();
            module.async_function("changed", move |_| {
                let receiver = changed_registry
                    .changed()
                    .map_err(|error| HostError::new(error.to_string()))?;
                Ok(async move {
                    let paths = receiver
                        .recv()
                        .await
                        .map_err(|_| HostError::new(UNLOADED))?
                        .map_err(HostError::new)?;
                    Ok(to_host(serde_json::json!(paths)))
                })
            })
        }
        None => module,
    }
}

fn range(arguments: &HostArguments) -> Result<(u64, u64), HostError> {
    let options = arguments
        .get(1)
        .ok_or_else(|| HostError::new("read expects { offset, maxBytes }"))?;
    let offset = whole(options.get("offset"))?;
    let max_bytes = whole(options.get("maxBytes"))?;
    if max_bytes > MAX_BYTES {
        return Err(HostError::new(format!(
            "maxBytes is {max_bytes}, over the {MAX_BYTES}-byte limit"
        )));
    }
    Ok((offset, max_bytes))
}

fn whole(value: Option<&HostValue>) -> Result<u64, HostError> {
    let number = value
        .and_then(HostValue::as_number)
        .filter(|number| {
            number.is_finite()
                && *number >= 0.0
                && number.fract() == 0.0
                && *number <= 9_007_199_254_740_992.0
        })
        .ok_or_else(|| HostError::new("offset and maxBytes must be whole numbers"))?;
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "filtered to a finite whole number from 0 through 2^53, which fits in u64"
    )]
    Ok(number as u64)
}
