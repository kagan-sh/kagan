use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Arc;

use crate::host_fs;
use crate::source::{Fingerprint, Folder, Snapshot, WatchId};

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

    pub(crate) fn add(&mut self, id: WatchId, notify: FolderNotify, entries: &Snapshot) {
        if self.registrations.is_empty() {
            self.entries = entries.clone();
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

    pub(crate) fn process(
        &mut self,
        folder: &Folder,
        current: Snapshot,
    ) -> Vec<(FolderNotify, FolderEvent)> {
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

pub(crate) fn snapshot(folder: &Folder) -> Snapshot {
    host_fs::entry_names(folder)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|name| host_fs::fingerprint(folder, &name).map(|print| (name, print)))
        .collect()
}
