use std::path::{Path, PathBuf};

use gpui_kit::{AppContext as _, AsyncApp};
use kg_domain::{OpResult, ThreadId};

use crate::host::database::{Database, Result};

const LIMIT: usize = 2000;

pub(super) async fn files(database: Database, id: ThreadId, cx: &mut AsyncApp) -> Result<OpResult> {
    let root = crate::thread::ready_environment(&database, &id).await?.path;
    Ok(OpResult::Files(
        cx.background_spawn(async move { paths(&root) }).await,
    ))
}

fn paths(root: &Path) -> Vec<PathBuf> {
    let Ok(output) = std::process::Command::new("git")
        .arg("-C")
        .arg(root)
        .args([
            "-c",
            "core.quotepath=false",
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ])
        .output()
    else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    let mut paths: Vec<PathBuf> = output
        .stdout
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
