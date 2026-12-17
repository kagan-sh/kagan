use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, Weak};

use kg_watch::{Change, Folder, WatchId, Watcher};

use crate::files::{self, Error, Root};
use crate::runtime::error_kind::UNLOADED;

const MAX_WATCHES: usize = 16;

#[derive(Clone)]
pub(crate) struct Watches {
    inner: Arc<WatchInner>,
}

struct WatchInner {
    state: Mutex<State>,
}

struct State {
    registrations: BTreeMap<String, Registered>,
    targets: BTreeMap<PathBuf, String>,
    pending: BTreeSet<String>,
    waiter: Option<async_channel::Sender<Result<Vec<String>, String>>>,
    closed: bool,
}

struct Registered {
    target: PathBuf,
    id: WatchId,
}

impl Watches {
    pub(crate) fn new() -> Self {
        Self {
            inner: Arc::new(WatchInner {
                state: Mutex::new(State {
                    registrations: BTreeMap::new(),
                    targets: BTreeMap::new(),
                    pending: BTreeSet::new(),
                    waiter: None,
                    closed: false,
                }),
            }),
        }
    }

    pub(crate) fn watch(
        &self,
        watcher: &Watcher,
        roots: &[Root],
        data_dir: &Path,
        text: &str,
    ) -> Result<(), Error> {
        {
            let state = self.lock();
            if state.closed {
                return Err(Error::IoMessage(io::Error::other(UNLOADED)));
            }
            if state.registrations.contains_key(text) {
                return Ok(());
            }
        }
        let raw = Path::new(text);
        let joined = if raw.is_absolute() {
            raw.to_path_buf()
        } else {
            data_dir.join(raw)
        };
        let opened = files::accept(roots, &joined)?;
        let Some(name) = opened.relative.file_name().map(OsStr::to_os_string) else {
            return Err(Error::NotAFile(opened.absolute.clone()));
        };
        if let Ok(meta) = opened.dir.symlink_metadata(&opened.relative)
            && meta.is_dir()
        {
            return Err(Error::NotAFile(opened.absolute.clone()));
        }
        let parent = opened
            .relative
            .parent()
            .unwrap_or_else(|| Path::new(""))
            .to_path_buf();
        let parent_absolute = opened
            .absolute
            .parent()
            .map_or_else(|| opened.absolute.clone(), Path::to_path_buf);
        let root_file = files::root_file(opened.dir).map_err(Error::IoMessage)?;
        let folder = Folder::open(&root_file, &parent, &parent_absolute).map_err(|error| {
            if error.kind() == io::ErrorKind::NotFound {
                Error::NoFolder(opened.absolute.clone())
            } else {
                Error::IoMessage(error)
            }
        })?;
        let target = opened.absolute.clone();
        {
            let state = self.lock();
            if state.closed {
                return Err(Error::IoMessage(io::Error::other(UNLOADED)));
            }
            if state.registrations.contains_key(text) || state.targets.contains_key(&target) {
                return Ok(());
            }
            if state.registrations.len() >= MAX_WATCHES {
                return Err(Error::TooManyWatches);
            }
        }
        let weak = Arc::downgrade(&self.inner);
        let callback_target = target.clone();
        let notify = move |change: Change| {
            let Some(inner) = Weak::upgrade(&weak) else {
                return;
            };
            notify(&inner, &callback_target, change.ended);
        };
        let id = watcher
            .watch(folder, name, notify)
            .map_err(Error::IoMessage)?;
        let mut state = self.lock();
        if state.closed {
            drop(state);
            let _ = watcher.unwatch(id);
            return Err(Error::IoMessage(io::Error::other(UNLOADED)));
        }
        if state.targets.contains_key(&target) {
            drop(state);
            let _ = watcher.unwatch(id);
            return Ok(());
        }
        if state.registrations.len() >= MAX_WATCHES {
            drop(state);
            let _ = watcher.unwatch(id);
            return Err(Error::TooManyWatches);
        }
        state.registrations.insert(
            text.to_owned(),
            Registered {
                target: target.clone(),
                id,
            },
        );
        state.targets.insert(target, text.to_owned());
        Ok(())
    }

    pub(crate) fn unwatch(&self, watcher: &Watcher, text: &str) {
        let registration = {
            let mut state = self.lock();
            let Some(registration) = state.registrations.remove(text) else {
                return;
            };
            state.targets.remove(&registration.target);
            state.pending.remove(text);
            registration
        };
        let _ = watcher.unwatch(registration.id);
    }

    pub(crate) fn changed(
        &self,
    ) -> Result<async_channel::Receiver<Result<Vec<String>, String>>, Error> {
        let (sender, receiver) = async_channel::bounded(1);
        let mut state = self.lock();
        if state.closed {
            let _ = sender.try_send(Err(UNLOADED.to_owned()));
            return Ok(receiver);
        }
        if state.waiter.is_some() {
            return Err(Error::AlreadyWaiting);
        }
        if !state.pending.is_empty() {
            let paths: Vec<String> = std::mem::take(&mut state.pending).into_iter().collect();
            let _ = sender.try_send(Ok(paths));
            return Ok(receiver);
        }
        state.waiter = Some(sender);
        Ok(receiver)
    }

    pub(crate) fn close(&self, watcher: &Watcher) {
        let (ids, waiter) = {
            let mut state = self.lock();
            if state.closed {
                return;
            }
            state.closed = true;
            let ids: Vec<WatchId> = std::mem::take(&mut state.registrations)
                .into_values()
                .map(|registration| registration.id)
                .collect();
            state.targets.clear();
            state.pending.clear();
            (ids, state.waiter.take())
        };
        for id in ids {
            let _ = watcher.unwatch(id);
        }
        if let Some(waiter) = waiter {
            let _ = waiter.try_send(Err(UNLOADED.to_owned()));
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.inner
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

fn notify(inner: &WatchInner, target: &Path, ended: bool) {
    let mut state = inner.state.lock().unwrap_or_else(PoisonError::into_inner);
    if state.closed {
        return;
    }
    let Some(written) = state.targets.get(target).cloned() else {
        return;
    };
    if ended && let Some(registration) = state.registrations.remove(&written) {
        state.targets.remove(&registration.target);
    }
    state.pending.insert(written);
    if let Some(waiter) = state.waiter.take() {
        let paths: Vec<String> = state.pending.iter().cloned().collect();
        if waiter.try_send(Ok(paths)).is_ok() {
            state.pending.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{Watches, notify};

    #[test]
    fn a_dropped_waiter_keeps_the_change_pending() {
        let watches = Watches::new();
        let target = PathBuf::from("/watched/note.txt");
        {
            let mut state = watches.lock();
            state.targets.insert(target.clone(), "note.txt".to_owned());
            let (sender, receiver) = async_channel::bounded(1);
            drop(receiver);
            state.waiter = Some(sender);
        }
        notify(&watches.inner, &target, false);
        let receiver = watches.changed().unwrap();
        assert_eq!(
            receiver.try_recv().unwrap(),
            Ok(vec!["note.txt".to_owned()])
        );
    }
}
