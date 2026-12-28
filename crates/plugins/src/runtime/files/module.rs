use std::path::Path;
use std::sync::Arc;

use crate::area::to_host;
use crate::module::{HostArguments, HostError, HostModule, HostValue};
use crate::runtime::tasks::spawn;

use super::{Root, list_dir, read_at};

const MAX_BYTES: u64 = 1024 * 1024;

const DECLARATIONS: &str = "export function read(path: string, options: { offset: number; maxBytes: number }): Promise<{ text: string; next: number; size: number }>;\nexport function list(dir: string): Promise<{ path: string; size: number; modifiedMs: number }[]>;";

pub(crate) fn module(roots: Option<&Arc<Vec<Root>>>) -> HostModule {
    let module = HostModule::new("kagan/files").declarations(DECLARATIONS);
    let Some(roots) = roots else {
        return module;
    };
    let held = roots.clone();
    let read_roots = Arc::clone(&held);
    let list_roots = Arc::clone(&held);
    module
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
        })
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
