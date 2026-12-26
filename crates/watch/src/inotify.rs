use std::collections::{BTreeMap, HashMap};
use std::ffi::OsString;
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt as _;
use std::path::PathBuf;
use std::time::Duration;

use rustix::event::{EventfdFlags, Nsecs, PollFd, PollFlags, Secs, Timespec, eventfd, poll};
use rustix::fs::inotify::{self, CreateFlags, ReadFlags, WatchFlags};
use rustix::io::Errno;
use std::mem::MaybeUninit;

use crate::source::{Filter, Folder, SourceEvent};

pub(crate) struct Platform {
    inotify: OwnedFd,
    wake: OwnedFd,
    folders: BTreeMap<u64, FolderWatch>,
    wd_to_folder: HashMap<i32, u64>,
    folder_paths: HashMap<PathBuf, i32>,
    parent_watches: HashMap<i32, ParentWatch>,
    parent_paths: HashMap<PathBuf, i32>,
}

pub(crate) struct Wake {
    wake: OwnedFd,
}

struct FolderWatch {
    wd: i32,
    path: PathBuf,
    parent_wd: i32,
    parent_name: OsString,
    filter: Filter,
}

#[derive(Default)]
struct ParentWatch {
    children: HashMap<OsString, Vec<u64>>,
}

pub(crate) fn new() -> io::Result<(Platform, Wake)> {
    let inotify = inotify::init(CreateFlags::NONBLOCK | CreateFlags::CLOEXEC)?;
    let wake = eventfd(0, EventfdFlags::NONBLOCK | EventfdFlags::CLOEXEC)?;
    let wake_copy = rustix::io::dup(&wake)?;
    Ok((
        Platform {
            inotify,
            wake,
            folders: BTreeMap::new(),
            wd_to_folder: HashMap::new(),
            folder_paths: HashMap::new(),
            parent_watches: HashMap::new(),
            parent_paths: HashMap::new(),
        },
        Wake { wake: wake_copy },
    ))
}

impl Wake {
    pub(crate) fn wake(&self) -> io::Result<()> {
        let value = 1_u64.to_ne_bytes();
        match rustix::io::write(&self.wake, &value) {
            Ok(_) | Err(Errno::AGAIN) => Ok(()),
            Err(error) => Err(error.into()),
        }
    }
}

impl Platform {
    pub(crate) fn add_folder(
        &mut self,
        id: u64,
        folder: &Folder,
        filter: &Filter,
        _entries: Option<&crate::source::Snapshot>,
    ) -> io::Result<()> {
        if let Some(watch) = self.folders.get_mut(&id) {
            watch.filter = filter.clone();
            return Ok(());
        }
        let flags = WatchFlags::CLOSE_WRITE
            | WatchFlags::MODIFY
            | WatchFlags::ATTRIB
            | WatchFlags::CREATE
            | WatchFlags::DELETE
            | WatchFlags::MOVED_FROM
            | WatchFlags::MOVED_TO
            | WatchFlags::DELETE_SELF
            | WatchFlags::MOVE_SELF
            | WatchFlags::ONLYDIR
            | WatchFlags::DONT_FOLLOW;
        let wd = inotify::add_watch(&self.inotify, &folder.path, flags)?;
        let Some(parent_path) = folder.path.parent().map(PathBuf::from) else {
            let _ = inotify::remove_watch(&self.inotify, wd);
            return Err(io::Error::other("the watched folder has no parent"));
        };
        let Some(parent_name) = folder.path.file_name().map(OsString::from) else {
            let _ = inotify::remove_watch(&self.inotify, wd);
            return Err(io::Error::other("the watched folder has no name"));
        };
        let parent_wd = if let Some(&parent_wd) = self
            .parent_paths
            .get(&parent_path)
            .or_else(|| self.folder_paths.get(&parent_path))
        {
            self.parent_paths.insert(parent_path, parent_wd);
            parent_wd
        } else {
            let flags = WatchFlags::DELETE
                | WatchFlags::MOVED_FROM
                | WatchFlags::MOVE_SELF
                | WatchFlags::ONLYDIR
                | WatchFlags::DONT_FOLLOW;
            match inotify::add_watch(&self.inotify, &parent_path, flags) {
                Ok(parent_wd) => {
                    self.parent_paths.insert(parent_path, parent_wd);
                    parent_wd
                }
                Err(error) => {
                    let _ = inotify::remove_watch(&self.inotify, wd);
                    return Err(error.into());
                }
            }
        };
        self.wd_to_folder.insert(wd, id);
        self.folder_paths.insert(folder.path.clone(), wd);
        self.parent_watches
            .entry(parent_wd)
            .or_default()
            .children
            .entry(parent_name.clone())
            .or_default()
            .push(id);
        self.folders.insert(
            id,
            FolderWatch {
                wd,
                path: folder.path.clone(),
                parent_wd,
                parent_name,
                filter: filter.clone(),
            },
        );
        Ok(())
    }

    pub(crate) fn remove_folder(&mut self, id: u64) {
        let Some(watch) = self.folders.remove(&id) else {
            return;
        };
        self.wd_to_folder.remove(&watch.wd);
        self.folder_paths.remove(&watch.path);
        if !self.parent_watches.contains_key(&watch.wd) {
            let _ = inotify::remove_watch(&self.inotify, watch.wd);
        }
        let mut remove_parent = false;
        if let Some(parent) = self.parent_watches.get_mut(&watch.parent_wd) {
            if let Some(children) = parent.children.get_mut(&watch.parent_name) {
                children.retain(|&child| child != id);
                if children.is_empty() {
                    parent.children.remove(&watch.parent_name);
                }
            }
            remove_parent = parent.children.is_empty();
        }
        if remove_parent {
            self.parent_watches.remove(&watch.parent_wd);
            self.parent_paths
                .retain(|_, &mut parent_wd| parent_wd != watch.parent_wd);
            if !self.wd_to_folder.contains_key(&watch.parent_wd) {
                let _ = inotify::remove_watch(&self.inotify, watch.parent_wd);
            }
        }
    }

    pub(crate) fn wait(&mut self, timeout: Option<Duration>) -> io::Result<Vec<SourceEvent>> {
        let mut fds = [
            PollFd::new(&self.inotify, PollFlags::IN),
            PollFd::new(&self.wake, PollFlags::IN),
        ];
        let timeout = timeout.map(|duration| Timespec {
            tv_sec: Secs::try_from(duration.as_secs()).unwrap_or(Secs::MAX),
            tv_nsec: Nsecs::from(duration.subsec_nanos()),
        });
        poll(&mut fds, timeout.as_ref())?;
        let mut out = Vec::new();
        if fds[1].revents().contains(PollFlags::IN) {
            let mut value = [0_u8; 8];
            let _ = rustix::io::read(&self.wake, &mut value);
        }
        if fds[0].revents().contains(PollFlags::IN) {
            self.read_events(&mut out);
        }
        Ok(out)
    }

    fn read_events(&mut self, out: &mut Vec<SourceEvent>) {
        let mut buffer = [MaybeUninit::<u8>::uninit(); 4096];
        let mut reader = inotify::Reader::new(&self.inotify, &mut buffer);
        while let Ok(entry) = reader.next() {
            let events = entry.events();
            if events.contains(ReadFlags::QUEUE_OVERFLOW) {
                out.extend(
                    self.wd_to_folder
                        .values()
                        .copied()
                        .map(SourceEvent::Activity),
                );
                continue;
            }
            let wd = entry.wd();
            if let Some(&id) = self.wd_to_folder.get(&wd) {
                if events
                    .intersects(ReadFlags::DELETE_SELF | ReadFlags::MOVE_SELF | ReadFlags::IGNORED)
                {
                    out.push(SourceEvent::Gone(id));
                } else if self
                    .folders
                    .get(&id)
                    .is_some_and(|folder| match &folder.filter {
                        Filter::All => true,
                        Filter::Names(names) => entry.file_name().is_some_and(|name| {
                            names.contains(std::ffi::OsStr::from_bytes(name.to_bytes()))
                        }),
                    })
                {
                    out.push(SourceEvent::Activity(id));
                }
            }
            if let Some(parent) = self.parent_watches.get(&wd) {
                if events
                    .intersects(ReadFlags::DELETE_SELF | ReadFlags::MOVE_SELF | ReadFlags::IGNORED)
                {
                    out.extend(
                        parent
                            .children
                            .values()
                            .flatten()
                            .copied()
                            .map(SourceEvent::Gone),
                    );
                } else if events.intersects(ReadFlags::DELETE | ReadFlags::MOVED_FROM)
                    && let Some(name) = entry.file_name()
                    && let Some(ids) = parent
                        .children
                        .get(std::ffi::OsStr::from_bytes(name.to_bytes()))
                {
                    out.extend(ids.iter().copied().map(SourceEvent::Gone));
                }
            }
        }
    }
}
