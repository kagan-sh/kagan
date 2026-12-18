//! One watch thread for kagan: it sleeps in the kernel and reports changed files.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

#[cfg(target_os = "macos")]
mod kqueue;
#[cfg(target_os = "macos")]
use kqueue as platform;
#[cfg(target_os = "linux")]
mod inotify;
#[cfg(target_os = "linux")]
use inotify as platform;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as platform;
#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
mod unsupported;
#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
use unsupported as platform;
#[cfg(any(windows, test))]
mod names;

#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as host_fs;
#[cfg(not(any(unix, windows)))]
use unsupported as host_fs;
#[cfg(windows)]
use windows as host_fs;

#[cfg(test)]
mod tests;

const SETTLE: Duration = Duration::from_millis(100);

#[cfg(any(windows, test))]
fn retry_arm(
    attempts: usize,
    mut arm: impl FnMut() -> io::Result<()>,
    retryable: impl Fn(&io::Error) -> bool,
) -> io::Result<()> {
    let mut remaining = attempts.max(1);
    loop {
        let error = match arm() {
            Ok(()) => return Ok(()),
            Err(error) => error,
        };
        remaining -= 1;
        if remaining == 0 || !retryable(&error) {
            return Err(error);
        }
    }
}

pub struct Folder {
    pub(crate) path: PathBuf,
    #[cfg(any(unix, windows))]
    pub(crate) dir: File,
}

impl Folder {
    /// Opens the folder at `relative` inside `root` without following links.
    ///
    /// # Errors
    ///
    /// When a folder component is missing, is a link, or cannot be opened.
    pub fn open(root: &File, relative: &Path, absolute: &Path) -> io::Result<Self> {
        host_fs::open_folder(root, relative, absolute)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Fingerprint {
    dev: u64,
    ino: u64,
    size: u64,
    mtime_ns: i128,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WatchId(u64);

#[derive(Debug)]
pub struct Change {
    pub path: PathBuf,
    pub ended: bool,
}

pub type Notify = Arc<dyn Fn(Change) + Send + Sync>;

pub(crate) enum SourceEvent {
    Activity(u64),
    Gone(u64),
}

#[derive(Clone)]
pub struct Watcher {
    inner: Arc<Inner>,
}

struct Inner {
    state: Mutex<Shared>,
    folders: Arc<AtomicUsize>,
    #[cfg(test)]
    wake_count: Arc<std::sync::atomic::AtomicU64>,
}

struct Shared {
    control: Option<Control>,
    join: Option<JoinHandle<()>>,
}

struct Control {
    commands: std::sync::mpsc::Sender<Command>,
    wake: platform::Wake,
}

enum Command {
    Watch {
        folder: Folder,
        name: OsString,
        notify: Notify,
        reply: SyncSender<io::Result<WatchId>>,
    },
    Unwatch {
        id: WatchId,
        reply: SyncSender<()>,
    },
    Shutdown,
}

impl Default for Watcher {
    fn default() -> Self {
        Self::new()
    }
}

impl Watcher {
    #[must_use]
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Inner {
                state: Mutex::new(Shared {
                    control: None,
                    join: None,
                }),
                folders: Arc::new(AtomicUsize::new(0)),
                #[cfg(test)]
                wake_count: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            }),
        }
    }

    #[must_use]
    pub fn folder_count(&self) -> usize {
        self.inner.folders.load(Ordering::SeqCst)
    }

    #[cfg(test)]
    pub(crate) fn reset_wake_count(&self) {
        self.inner.wake_count.store(0, Ordering::SeqCst);
    }

    #[cfg(test)]
    pub(crate) fn wake_count(&self) -> u64 {
        self.inner.wake_count.load(Ordering::SeqCst)
    }

    /// Arms a watch on `name` in `folder` and calls `notify` after changes settle.
    ///
    /// # Errors
    ///
    /// When the platform cannot watch the folder or its file.
    pub fn watch(
        &self,
        folder: Folder,
        name: OsString,
        notify: impl Fn(Change) + Send + Sync + 'static,
    ) -> io::Result<WatchId> {
        let notify: Notify = Arc::new(notify);
        let (reply, answer) = std::sync::mpsc::sync_channel(1);
        {
            let mut state = self
                .inner
                .state
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            self.start(&mut state)?;
            let control = state
                .control
                .as_ref()
                .ok_or_else(|| io::Error::other("the watch thread did not start"))?;
            control
                .commands
                .send(Command::Watch {
                    folder,
                    name,
                    notify,
                    reply,
                })
                .map_err(|_| io::Error::other("the watch thread stopped"))?;
            control.wake.wake()?;
        }
        answer
            .recv()
            .map_err(|_| io::Error::other("the watch thread stopped"))?
    }

    /// Removes a watch and waits for the thread to drop its folder when empty.
    ///
    /// # Errors
    ///
    /// When the watch thread has stopped.
    pub fn unwatch(&self, id: WatchId) -> io::Result<()> {
        let (reply, answer) = std::sync::mpsc::sync_channel(1);
        {
            let state = self
                .inner
                .state
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let Some(control) = state.control.as_ref() else {
                return Ok(());
            };
            if control
                .commands
                .send(Command::Unwatch { id, reply })
                .is_err()
            {
                return Err(io::Error::other("the watch thread stopped"));
            }
            control.wake.wake()?;
        }
        answer
            .recv()
            .map_err(|_| io::Error::other("the watch thread stopped"))
    }

    fn start(&self, state: &mut Shared) -> io::Result<()> {
        if state.control.is_some() {
            return Ok(());
        }
        let (commands, receiver) = std::sync::mpsc::channel();
        let (platform, wake) = platform::new()?;
        let folders = Arc::clone(&self.inner.folders);
        #[cfg(test)]
        let wake_count = Arc::clone(&self.inner.wake_count);
        let join = thread::Builder::new()
            .name("kg-watch".into())
            .spawn(move || {
                #[cfg(test)]
                run(platform, &receiver, &folders, &wake_count);
                #[cfg(not(test))]
                run(platform, &receiver, &folders);
            })?;
        state.control = Some(Control { commands, wake });
        state.join = Some(join);
        Ok(())
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        let (control, join) = {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            (state.control.take(), state.join.take())
        };
        if let Some(control) = control {
            let _ = control.commands.send(Command::Shutdown);
            let _ = control.wake.wake();
        }
        if let Some(join) = join {
            let _ = join.join();
        }
    }
}

struct ThreadState {
    platform: platform::Platform,
    folders: BTreeMap<PathBuf, FolderState>,
    next_folder: u64,
    next_watch: u64,
    shared_folders: Arc<AtomicUsize>,
}

struct FolderState {
    id: u64,
    folder: Folder,
    names: BTreeMap<OsString, Vec<Registration>>,
    deadline: Option<Instant>,
    gone: bool,
}

struct Registration {
    id: WatchId,
    notify: Notify,
    baseline: Option<Fingerprint>,
}

fn run(
    platform: platform::Platform,
    commands: &Receiver<Command>,
    folders: &Arc<AtomicUsize>,
    #[cfg(test)] wake_count: &Arc<std::sync::atomic::AtomicU64>,
) {
    let mut state = ThreadState {
        platform,
        folders: BTreeMap::new(),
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
                    name,
                    notify,
                    reply,
                }) => {
                    let result = self.add_watch(folder, name, notify);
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

    fn add_watch(&mut self, folder: Folder, name: OsString, notify: Notify) -> io::Result<WatchId> {
        let path = folder.path.clone();
        if let Some(existing) = self.folders.get(&path) {
            let mut names: BTreeSet<OsString> = existing.names.keys().cloned().collect();
            names.insert(name.clone());
            self.platform
                .add_folder(existing.id, &existing.folder, &names)?;
            let current = host_fs::fingerprint(&existing.folder, &name);
            let id = self.new_watch_id();
            if let Some(existing) = self.folders.get_mut(&path) {
                existing.names.entry(name).or_default().push(Registration {
                    id,
                    notify,
                    baseline: current,
                });
            }
            return Ok(id);
        }
        let folder_id = self.next_folder;
        self.next_folder = self.next_folder.saturating_add(1);
        let mut names = BTreeSet::new();
        names.insert(name.clone());
        self.platform.add_folder(folder_id, &folder, &names)?;
        let current = host_fs::fingerprint(&folder, &name);
        let watch_id = self.new_watch_id();
        let mut names_map = BTreeMap::new();
        names_map.insert(
            name,
            vec![Registration {
                id: watch_id,
                notify,
                baseline: current,
            }],
        );
        self.folders.insert(
            path,
            FolderState {
                id: folder_id,
                folder,
                names: names_map,
                deadline: None,
                gone: false,
            },
        );
        self.shared_folders.fetch_add(1, Ordering::SeqCst);
        Ok(watch_id)
    }

    fn new_watch_id(&mut self) -> WatchId {
        let id = WatchId(self.next_watch);
        self.next_watch = self.next_watch.saturating_add(1);
        id
    }

    fn remove_watch(&mut self, id: WatchId) {
        let mut found = None;
        for (path, folder) in &mut self.folders {
            for (name, regs) in &mut folder.names {
                if let Some(index) = regs.iter().position(|reg| reg.id == id) {
                    regs.remove(index);
                    let empty = regs.is_empty();
                    found = Some((path.clone(), empty.then(|| name.clone())));
                    break;
                }
            }
            if found.is_some() {
                break;
            }
        }
        let Some((path, empty_name)) = found else {
            return;
        };
        let remove_folder = {
            let Some(folder) = self.folders.get_mut(&path) else {
                return;
            };
            if let Some(name) = empty_name {
                folder.names.remove(&name);
            }
            if folder.names.is_empty() {
                self.platform.remove_folder(folder.id);
                true
            } else {
                let names: BTreeSet<OsString> = folder.names.keys().cloned().collect();
                let _ = self.platform.add_folder(folder.id, &folder.folder, &names);
                false
            }
        };
        if remove_folder {
            self.folders.remove(&path);
            self.shared_folders.fetch_sub(1, Ordering::SeqCst);
        }
    }

    fn process_due(&mut self) {
        let now = Instant::now();
        let due: Vec<PathBuf> = self
            .folders
            .iter()
            .filter(|(_, folder)| folder.deadline.is_some_and(|at| at <= now))
            .map(|(path, _)| path.clone())
            .collect();
        for path in due {
            self.process_folder(&path);
        }
    }

    fn process_folder(&mut self, path: &Path) {
        let mut notices: Vec<(Notify, Change)> = Vec::new();
        let mut remove = false;
        if let Some(folder) = self.folders.get_mut(path) {
            folder.deadline = None;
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
                self.platform.remove_folder(folder.id);
                remove = true;
            } else {
                let names: BTreeSet<OsString> = folder.names.keys().cloned().collect();
                let _ = self.platform.add_folder(folder.id, &folder.folder, &names);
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
            }
        }
        if remove {
            self.folders.remove(path);
            self.shared_folders.fetch_sub(1, Ordering::SeqCst);
        }
        for (notify, change) in notices {
            notify(change);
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
        for event in events {
            match event {
                SourceEvent::Activity(id) => {
                    if let Some(folder) = self.folders.values_mut().find(|folder| folder.id == id)
                        && !folder.gone
                    {
                        folder.deadline = Some(Instant::now() + SETTLE);
                    }
                }
                SourceEvent::Gone(id) => {
                    if let Some(folder) = self.folders.values_mut().find(|folder| folder.id == id) {
                        folder.gone = true;
                        folder.deadline = Some(Instant::now() + SETTLE);
                    }
                }
            }
        }
    }
}
