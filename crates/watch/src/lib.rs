//! One watch thread for kagan: it sleeps in the kernel and reports changed files.

use std::ffi::OsString;
use std::fs::File;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle, ThreadId};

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
mod command;
mod folder;
#[cfg(any(windows, test))]
mod names;
#[cfg(any(windows, test))]
mod retry;
mod source;
mod state;

pub use command::{Change, Notify};
use command::{Command, Target};
pub use folder::{FolderEvent, FolderEventKind};
pub use source::{Folder, WatchId};
use state::run;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|_| panic!("a shared lock was poisoned by a panicking holder"))
}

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

impl Folder {
    /// Opens the folder at `relative` inside `root` without following links.
    /// # Errors
    /// When a folder component is missing, is a link, or cannot be opened.
    pub fn open(root: &File, relative: &Path, absolute: &Path) -> io::Result<Self> {
        host_fs::open_folder(root, relative, absolute)
    }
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
    thread: ThreadId,
}

impl std::fmt::Debug for Watcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Watcher").finish_non_exhaustive()
    }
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
    /// # Errors
    /// When the platform cannot watch the folder or its file.
    pub fn watch(
        &self,
        folder: Folder,
        name: OsString,
        notify: impl Fn(Change) + Send + Sync + 'static,
    ) -> io::Result<WatchId> {
        self.add(
            folder,
            Target::File {
                name,
                notify: Arc::new(notify),
            },
        )
    }

    /// Watches every entry in `folder` and calls `notify` after changes settle.
    /// # Errors
    /// When the platform cannot watch the folder.
    pub fn watch_folder(
        &self,
        folder: Folder,
        notify: impl Fn(FolderEvent) + Send + Sync + 'static,
    ) -> io::Result<WatchId> {
        self.add(folder, Target::Folder(Arc::new(notify)))
    }

    fn add(&self, folder: Folder, target: Target) -> io::Result<WatchId> {
        let (reply, answer) = std::sync::mpsc::sync_channel(1);
        {
            let mut state = lock(&self.inner.state);
            self.start(&mut state)?;
            let control = state
                .control
                .as_ref()
                .ok_or_else(|| io::Error::other("the watch thread did not start"))?;
            if control.thread == thread::current().id() {
                return Err(io::Error::other("a watch callback cannot change watches"));
            }
            control
                .commands
                .send(Command::Watch {
                    folder,
                    target,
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
    /// # Errors
    /// When the watch thread has stopped.
    pub fn unwatch(&self, id: WatchId) -> io::Result<()> {
        let (reply, answer) = std::sync::mpsc::sync_channel(1);
        {
            let state = lock(&self.inner.state);
            let Some(control) = state.control.as_ref() else {
                return Ok(());
            };
            if control.thread == thread::current().id() {
                return Err(io::Error::other("a watch callback cannot change watches"));
            }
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
        let thread = join.thread().id();
        state.control = Some(Control {
            commands,
            wake,
            thread,
        });
        state.join = Some(join);
        Ok(())
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        let (control, join) = (state.control.take(), state.join.take());
        drop(state);
        if let Some(control) = control {
            let _ = control.commands.send(Command::Shutdown);
            let _ = control.wake.wake();
        }
        if let Some(join) = join {
            let _ = join.join();
        }
    }
}
