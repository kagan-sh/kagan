use std::path::{Path, PathBuf};

use kg_domain::{OpResult, ThreadId};

use crate::host::database::{Database, Result};
use crate::runtime::Runtime;

const LIMIT: usize = 2000;

pub(super) async fn files(database: Database, id: ThreadId, runtime: &Runtime) -> Result<OpResult> {
    let root = crate::host::database::ready_environment(&database, &id)
        .await?
        .path;
    Ok(OpResult::Files(
        runtime.spawn_blocking(move || paths(&root)).await,
    ))
}

fn paths(root: &Path) -> Vec<PathBuf> {
    let Ok(stdout) = crate::host::git::git_bytes(
        root,
        &[
            "-c",
            "core.quotepath=false",
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ],
        None,
    ) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = stdout
        .split(|byte| *byte == 0)
        .filter(|path| !path.is_empty())
        .filter_map(|path| std::str::from_utf8(path).ok().map(PathBuf::from))
        .take(LIMIT)
        .collect();
    paths.sort();
    paths
}

#[cfg(test)]
#[path = "files_test.rs"]
mod tests;
