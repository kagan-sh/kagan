#![expect(
    clippy::disallowed_types,
    reason = "temporary W0-B allowlist: UI filesystem and process call sites are cleaned up in W5"
)]
#![expect(
    clippy::disallowed_methods,
    reason = "temporary W0-B allowlist: UI filesystem and process call sites are cleaned up in W5"
)]
use std::path::{Path, PathBuf};

use gpui::{AppContext as _, AsyncApp, Context, Task, WeakEntity};
use kg_watch::{Folder, FolderEvent, FolderEventKind, WatchId, Watcher};

use crate::theme::state::ThemeState;
use crate::theme::{
    palette::reserved,
    state::{CatalogEntry, Source},
};
use kg_domain::ThemeFile;

struct Armed {
    watcher: Watcher,
    id: WatchId,
    target: PathBuf,
    folder: bool,
    events: async_channel::Receiver<FolderEvent>,
}

impl Drop for Armed {
    fn drop(&mut self) {
        let _ = self.watcher.unwatch(self.id);
    }
}

pub(crate) fn open_folder(path: &Path) -> std::io::Result<Folder> {
    let root = root_handle(path)?;
    Folder::open(&root, Path::new(""), path)
}

#[cfg(not(windows))]
pub(crate) fn root_handle(path: &Path) -> std::io::Result<std::fs::File> {
    std::fs::File::open(path)
}

#[cfg(windows)]
pub(crate) fn root_handle(path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt as _;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)
}

pub(super) fn spawn(dir: PathBuf, cx: &mut Context<ThemeState>) -> Task<()> {
    cx.spawn(async move |this, cx| {
        let watcher = Watcher::new();
        let mut current: Option<Armed> = None;
        loop {
            let folder = dir.is_dir();
            let target = if folder {
                dir.clone()
            } else {
                match dir.parent() {
                    Some(parent) => parent.to_path_buf(),
                    None => return,
                }
            };
            if current
                .as_ref()
                .is_none_or(|armed| armed.target != target || armed.folder != folder)
            {
                current = None;
                current = match arm(&watcher, target, folder) {
                    Ok(armed) => Some(armed),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound && folder => {
                        continue;
                    }
                    Err(_) => return,
                };
                if !folder && dir.is_dir() {
                    current = None;
                    continue;
                }
                if reload_user(&this, dir.clone(), cx).await.is_none() {
                    return;
                }
            }
            let events = match current.as_ref() {
                Some(armed) => armed.events.clone(),
                None => continue,
            };
            let Ok(event) = events.recv().await else {
                return;
            };
            let Some(armed) = current.as_ref() else {
                continue;
            };
            if armed.folder {
                if event.path == dir && event.kind == FolderEventKind::Removed {
                    current = None;
                    continue;
                }
                if event.path.extension().is_some_and(|ext| ext == "json")
                    && reload_user(&this, dir.clone(), cx).await.is_none()
                {
                    return;
                }
            } else if event.path == dir && dir.is_dir() {
                current = None;
            }
        }
    })
}

fn arm(watcher: &Watcher, target: PathBuf, folder: bool) -> std::io::Result<Armed> {
    let (sender, events) = async_channel::unbounded();
    let id = watcher.watch_folder(open_folder(&target)?, move |event| {
        let _ = sender.try_send(event);
    })?;
    Ok(Armed {
        watcher: watcher.clone(),
        id,
        target,
        folder,
        events,
    })
}

async fn reload_user(this: &WeakEntity<ThemeState>, dir: PathBuf, cx: &mut AsyncApp) -> Option<()> {
    let user = cx.background_spawn(async move { read_user(&dir) }).await;
    this.update(cx, |this, cx| this.set_user(user, cx)).ok()
}

pub(super) fn read_user(dir: &Path) -> Vec<CatalogEntry> {
    let mut user = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_none_or(|ext| ext != "json") {
                continue;
            }
            let Some(id) = path.file_stem().and_then(|id| id.to_str()) else {
                continue;
            };
            if reserved(id) || !kg_domain::valid_theme_id(id) {
                continue;
            }
            let file = ThemeFile::read(&path).map_err(|error| error.to_string());
            user.push(CatalogEntry {
                id: id.into(),
                source: Source::User,
                file,
            });
        }
    }
    user.sort_by(|a, b| a.id.cmp(&b.id));
    user
}
