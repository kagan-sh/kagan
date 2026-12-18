use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Arc;

use crate::{Fingerprint, Folder, WatchId, host_fs};

/// What happened to one entry in a watched folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FolderEventKind {
    Created,
    Modified,
    Removed,
}

/// One change to an entry in a watched folder.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FolderEvent {
    pub path: PathBuf,
    pub kind: FolderEventKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Filter {
    Names(BTreeSet<OsString>),
    All,
}

pub(crate) type FolderNotify = Arc<dyn Fn(FolderEvent) + Send + Sync>;

#[derive(Default)]
pub(crate) struct FolderWatches {
    registrations: Vec<FolderRegistration>,
    entries: BTreeMap<OsString, Fingerprint>,
}

struct FolderRegistration {
    id: WatchId,
    notify: FolderNotify,
}

impl FolderWatches {
    pub(crate) fn is_empty(&self) -> bool {
        self.registrations.is_empty()
    }

    pub(crate) fn contains(&self, id: WatchId) -> bool {
        self.registrations.iter().any(|reg| reg.id == id)
    }

    pub(crate) fn add(&mut self, id: WatchId, notify: FolderNotify, folder: &Folder) {
        if self.registrations.is_empty() {
            self.entries = snapshot(folder);
        }
        self.registrations.push(FolderRegistration { id, notify });
    }

    pub(crate) fn remove(&mut self, id: WatchId) {
        self.registrations.retain(|reg| reg.id != id);
        if self.registrations.is_empty() {
            self.entries.clear();
        }
    }

    pub(crate) fn gone(&mut self, folder: &Folder) -> Vec<(FolderNotify, FolderEvent)> {
        let event = FolderEvent {
            path: folder.path.clone(),
            kind: FolderEventKind::Removed,
        };
        self.entries.clear();
        std::mem::take(&mut self.registrations)
            .into_iter()
            .map(|reg| (reg.notify, event.clone()))
            .collect()
    }

    pub(crate) fn process(&mut self, folder: &Folder) -> Vec<(FolderNotify, FolderEvent)> {
        let current = snapshot(folder);
        let mut changes = Vec::new();
        for (name, before) in &self.entries {
            match current.get(name) {
                Some(after) if after != before => {
                    changes.push((name.clone(), FolderEventKind::Modified));
                }
                None => changes.push((name.clone(), FolderEventKind::Removed)),
                Some(_) => {}
            }
        }
        for name in current.keys() {
            if !self.entries.contains_key(name) {
                changes.push((name.clone(), FolderEventKind::Created));
            }
        }
        self.entries = current;
        let mut notices = Vec::new();
        for (name, kind) in changes {
            let event = FolderEvent {
                path: folder.path.join(&name),
                kind,
            };
            for reg in &self.registrations {
                notices.push((Arc::clone(&reg.notify), event.clone()));
            }
        }
        notices
    }
}

fn snapshot(folder: &Folder) -> BTreeMap<OsString, Fingerprint> {
    host_fs::entry_names(folder)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|name| host_fs::fingerprint(folder, &name).map(|print| (name, print)))
        .collect()
}
