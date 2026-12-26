use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use crate::command::{Change, Command, Notify, Registration, Target};
use crate::folder::FolderEvent;
use crate::folder::{FolderNotify, FolderWatches};
use crate::source::{Filter, Folder, SourceEvent, WatchId};
use crate::{host_fs, platform};

const SETTLE: Duration = Duration::from_millis(100);

const MAX_SETTLE: Duration = Duration::from_secs(1);

struct FolderState {
    folder: Folder,
    names: BTreeMap<OsString, Vec<Registration>>,
    folder_watches: FolderWatches,
    first_activity: Option<Instant>,
    deadline: Option<Instant>,
    gone: bool,
}

impl FolderState {
    fn filter(&self) -> Filter {
        if self.folder_watches.is_empty() {
            Filter::Names(self.names.keys().cloned().collect())
        } else {
            Filter::All
        }
    }

    fn schedule(&mut self, now: Instant) {
        let first = *self.first_activity.get_or_insert(now);
        self.deadline = Some(next_deadline(first, now));
    }
}

fn next_deadline(first: Instant, now: Instant) -> Instant {
    (now + SETTLE).min(first + MAX_SETTLE)
}

struct ThreadState {
    platform: platform::Platform,
    folders: BTreeMap<u64, FolderState>,
    by_path: BTreeMap<PathBuf, u64>,
    by_watch: BTreeMap<WatchId, u64>,
    next_folder: u64,
    next_watch: u64,
    shared_folders: Arc<AtomicUsize>,
}

pub(crate) fn run(
    platform: platform::Platform,
    commands: &Receiver<Command>,
    folders: &Arc<AtomicUsize>,
    #[cfg(test)] wake_count: &Arc<std::sync::atomic::AtomicU64>,
) {
    let mut state = ThreadState {
        platform,
        folders: BTreeMap::new(),
        by_path: BTreeMap::new(),
        by_watch: BTreeMap::new(),
        next_folder: 0,
        next_watch: 0,
        shared_folders: Arc::clone(folders),
    };
    loop {
        if state.process_commands(commands) {
            break;
        }
        state.process_due();
        let timeout = state.next_timeout();
        let events = match state.platform.wait(timeout) {
            Ok(events) => events,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => Vec::new(),
            Err(_) => break,
        };
        #[cfg(test)]
        wake_count.fetch_add(1, Ordering::SeqCst);
        state.apply_events(events);
    }
}

impl ThreadState {
    fn process_commands(&mut self, commands: &Receiver<Command>) -> bool {
        loop {
            match commands.try_recv() {
                Ok(Command::Watch {
                    folder,
                    target,
                    reply,
                }) => {
                    let result = self.add_watch(folder, target);
                    let _ = reply.send(result);
                }
                Ok(Command::Unwatch { id, reply }) => {
                    self.remove_watch(id);
                    let _ = reply.send(());
                }
                Ok(Command::Shutdown) | Err(TryRecvError::Disconnected) => return true,
                Err(TryRecvError::Empty) => return false,
            }
        }
    }

    fn add_watch(&mut self, folder: Folder, target: Target) -> io::Result<WatchId> {
        let path = folder.path.clone();
        let id = self.new_watch_id();
        if let Some(&folder_id) = self.by_path.get(&path) {
            let existing = self
                .folders
                .get(&folder_id)
                .ok_or_else(|| io::Error::other("the watch folder disappeared"))?;
            let filter = match &target {
                Target::File { name, .. } if existing.folder_watches.is_empty() => Filter::Names(
                    existing
                        .names
                        .keys()
                        .chain(std::iter::once(name))
                        .cloned()
                        .collect(),
                ),
                _ => Filter::All,
            };
            let snapshot =
                matches!(filter, Filter::All).then(|| crate::folder::snapshot(&existing.folder));
            self.platform
                .add_folder(folder_id, &existing.folder, &filter, snapshot.as_ref())?;
            let existing = self
                .folders
                .get_mut(&folder_id)
                .ok_or_else(|| io::Error::other("the watch folder disappeared"))?;
            match target {
                Target::File { name, notify } => {
                    let baseline = host_fs::fingerprint(&existing.folder, &name);
                    existing.names.entry(name).or_default().push(Registration {
                        id,
                        notify,
                        baseline,
                    });
                }
                Target::Folder(notify) => {
                    if let Some(entries) = snapshot.as_ref() {
                        existing.folder_watches.add(id, notify, entries);
                    }
                }
            }
            self.by_watch.insert(id, folder_id);
            return Ok(id);
        }
        let folder_id = self.next_folder;
        self.next_folder = self.next_folder.saturating_add(1);
        let mut names = BTreeSet::new();
        let mut names_map = BTreeMap::new();
        let mut folder_watches = FolderWatches::default();
        let snapshot =
            matches!(target, Target::Folder(_)).then(|| crate::folder::snapshot(&folder));
        let filter = match target {
            Target::File { name, notify } => {
                names.insert(name.clone());
                let baseline = host_fs::fingerprint(&folder, &name);
                names_map.insert(
                    name,
                    vec![Registration {
                        id,
                        notify,
                        baseline,
                    }],
                );
                Filter::Names(names)
            }
            Target::Folder(notify) => {
                if let Some(entries) = snapshot.as_ref() {
                    folder_watches.add(id, notify, entries);
                }
                Filter::All
            }
        };
        self.platform
            .add_folder(folder_id, &folder, &filter, snapshot.as_ref())?;
        self.folders.insert(
            folder_id,
            FolderState {
                folder,
                names: names_map,
                folder_watches,
                first_activity: None,
                deadline: None,
                gone: false,
            },
        );
        self.by_path.insert(path, folder_id);
        self.by_watch.insert(id, folder_id);
        self.shared_folders.fetch_add(1, Ordering::SeqCst);
        Ok(id)
    }

    fn new_watch_id(&mut self) -> WatchId {
        let id = WatchId(self.next_watch);
        self.next_watch = self.next_watch.saturating_add(1);
        id
    }

    fn remove_watch(&mut self, id: WatchId) {
        let Some(folder_id) = self.by_watch.remove(&id) else {
            return;
        };
        let mut refresh = false;
        if let Some(folder) = self.folders.get_mut(&folder_id) {
            let mut emptied = None;
            for (name, regs) in &mut folder.names {
                if let Some(index) = regs.iter().position(|reg| reg.id == id) {
                    regs.remove(index);
                    if regs.is_empty() {
                        emptied = Some(name.clone());
                    }
                    break;
                }
            }
            if let Some(name) = emptied {
                folder.names.remove(&name);
                refresh = true;
            } else if folder.folder_watches.contains(id) {
                folder.folder_watches.remove(id);
                refresh = true;
            }
        }
        if refresh {
            self.refresh_folder(folder_id);
        }
    }

    fn refresh_folder(&mut self, id: u64) {
        let remove = {
            let Some(folder) = self.folders.get(&id) else {
                return;
            };
            if folder.names.is_empty() && folder.folder_watches.is_empty() {
                self.platform.remove_folder(id);
                true
            } else {
                let filter = folder.filter();
                let snapshot =
                    matches!(filter, Filter::All).then(|| crate::folder::snapshot(&folder.folder));
                let _ = self
                    .platform
                    .add_folder(id, &folder.folder, &filter, snapshot.as_ref());
                false
            }
        };
        if remove {
            if let Some(folder) = self.folders.remove(&id) {
                self.by_path.remove(&folder.folder.path);
            }
            self.shared_folders.fetch_sub(1, Ordering::SeqCst);
        }
    }

    fn process_due(&mut self) {
        let now = Instant::now();
        let due: Vec<u64> = self
            .folders
            .iter()
            .filter(|(_, folder)| folder.deadline.is_some_and(|at| at <= now))
            .map(|(id, _)| *id)
            .collect();
        for id in due {
            self.process_folder(id);
        }
    }

    fn process_folder(&mut self, id: u64) {
        let mut notices: Vec<(Notify, Change)> = Vec::new();
        let mut folder_notices: Vec<(FolderNotify, FolderEvent)> = Vec::new();
        let mut remove = false;
        if let Some(folder) = self.folders.get_mut(&id) {
            folder.deadline = None;
            folder.first_activity = None;
            if folder.gone {
                for (name, regs) in std::mem::take(&mut folder.names) {
                    let full = folder.folder.path.join(&name);
                    for reg in regs {
                        notices.push((
                            reg.notify,
                            Change {
                                path: full.clone(),
                                ended: true,
                            },
                        ));
                    }
                }
                folder_notices = folder.folder_watches.gone(&folder.folder);
                self.platform.remove_folder(id);
                remove = true;
            } else {
                let filter = folder.filter();
                let snapshot =
                    matches!(filter, Filter::All).then(|| crate::folder::snapshot(&folder.folder));
                let _ = self
                    .platform
                    .add_folder(id, &folder.folder, &filter, snapshot.as_ref());
                for (name, regs) in &mut folder.names {
                    let current = host_fs::fingerprint(&folder.folder, name);
                    let full = folder.folder.path.join(name);
                    for reg in regs {
                        if reg.baseline != current {
                            reg.baseline = current;
                            notices.push((
                                Arc::clone(&reg.notify),
                                Change {
                                    path: full.clone(),
                                    ended: false,
                                },
                            ));
                        }
                    }
                }
                if !folder.folder_watches.is_empty() {
                    folder_notices = folder
                        .folder_watches
                        .process(&folder.folder, snapshot.unwrap_or_default());
                }
            }
        }
        if remove {
            if let Some(folder) = self.folders.remove(&id) {
                self.by_path.remove(&folder.folder.path);
            }
            self.by_watch.retain(|_, folder_id| *folder_id != id);
            self.shared_folders.fetch_sub(1, Ordering::SeqCst);
        }
        for (notify, change) in notices {
            notify(change);
        }
        for (notify, event) in folder_notices {
            notify(event);
        }
    }

    fn next_timeout(&self) -> Option<Duration> {
        let now = Instant::now();
        self.folders
            .values()
            .filter_map(|folder| folder.deadline)
            .min()
            .map(|deadline| deadline.saturating_duration_since(now))
    }

    fn apply_events(&mut self, events: Vec<SourceEvent>) {
        let now = Instant::now();
        for event in events {
            match event {
                SourceEvent::Activity(id) => {
                    if let Some(folder) = self.folders.get_mut(&id)
                        && !folder.gone
                    {
                        folder.schedule(now);
                    }
                }
                SourceEvent::Gone(id) => {
                    if let Some(folder) = self.folders.get_mut(&id) {
                        folder.gone = true;
                        folder.schedule(now);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::next_deadline;
    use super::{MAX_SETTLE, SETTLE};

    #[test]
    fn a_steady_stream_of_events_settles_within_max_settle() {
        let first = Instant::now();
        assert_eq!(next_deadline(first, first), first + SETTLE);
        assert_eq!(
            next_deadline(first, first + Duration::from_millis(950)),
            first + MAX_SETTLE
        );
        assert_eq!(
            next_deadline(first, first + Duration::from_secs(2)),
            first + MAX_SETTLE
        );
    }
}
