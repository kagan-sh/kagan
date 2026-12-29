use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use gpui::{AppContext as _, AsyncApp, Context, Task, WeakEntity};
use kg_core::ThemeFile;

use crate::theme::state::ThemeState;
use crate::theme::{
    palette::reserved,
    state::{CatalogEntry, Source},
};

const POLL: Duration = Duration::from_millis(200);

pub(crate) type Stamp = (u64, Option<SystemTime>);

pub(super) fn spawn(dir: PathBuf, cx: &mut Context<ThemeState>) -> Task<()> {
    cx.spawn(async move |this, cx| {
        let mut seen: Option<BTreeMap<OsString, Stamp>> = None;
        loop {
            let next = {
                let dir = dir.clone();
                cx.background_spawn(async move { snapshot(&dir) }).await
            };
            if seen.as_ref() != Some(&next) {
                seen = Some(next);
                if reload_user(&this, dir.clone(), cx).await.is_none() {
                    return;
                }
            }
            cx.background_executor().timer(POLL).await;
        }
    })
}

fn snapshot(dir: &Path) -> BTreeMap<OsString, Stamp> {
    let Ok(entries) = kg_core::local::read_dir_entries(dir) else {
        return BTreeMap::new();
    };
    entries
        .into_iter()
        .filter(|entry| entry.path.extension().is_some_and(|ext| ext == "json"))
        .map(|entry| (entry.name, (entry.len, entry.modified)))
        .collect()
}

pub(crate) fn file_stamp(path: &Path) -> Option<Stamp> {
    let meta = kg_core::local::file_meta(path).ok()?;
    Some((meta.len(), meta.modified().ok()))
}

async fn reload_user(this: &WeakEntity<ThemeState>, dir: PathBuf, cx: &mut AsyncApp) -> Option<()> {
    let user = cx.background_spawn(async move { read_user(&dir) }).await;
    this.update(cx, |this, cx| this.set_user(user, cx)).ok()
}

pub(super) fn read_user(dir: &Path) -> Vec<CatalogEntry> {
    let mut user = Vec::new();
    if let Ok(entries) = kg_core::local::read_dir_entries(dir) {
        for entry in entries {
            let path = entry.path;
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
