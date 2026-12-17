use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ffi::OsString;
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt as _;
use std::time::Duration;

use rustix::event::{EventfdFlags, Nsecs, PollFd, PollFlags, Secs, Timespec, eventfd, poll};
use rustix::fs::inotify::{self, CreateFlags, ReadFlags, WatchFlags};
use rustix::io::Errno;
use std::mem::MaybeUninit;

use crate::{Folder, SourceEvent};

pub(crate) struct Platform {
    inotify: OwnedFd,
    wake: OwnedFd,
    folders: BTreeMap<u64, FolderWatch>,
    wd_to_folder: HashMap<i32, u64>,
}

pub(crate) struct Wake {
    wake: OwnedFd,
}

struct FolderWatch {
    wd: i32,
    names: BTreeSet<OsString>,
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
        names: &BTreeSet<OsString>,
    ) -> io::Result<()> {
        if let Some(watch) = self.folders.get_mut(&id) {
            watch.names = names.clone();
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
        self.wd_to_folder.insert(wd, id);
        self.folders.insert(
            id,
            FolderWatch {
                wd,
                names: names.clone(),
            },
        );
        Ok(())
    }

    pub(crate) fn remove_folder(&mut self, id: u64) {
        if let Some(watch) = self.folders.remove(&id) {
            self.wd_to_folder.remove(&watch.wd);
            let _ = inotify::remove_watch(&self.inotify, watch.wd);
        }
    }

    pub(crate) fn wait(&mut self, timeout: Option<Duration>) -> io::Result<Vec<SourceEvent>> {
        let mut fds = [
            PollFd::new(&self.inotify, PollFlags::IN),
            PollFd::new(&self.wake, PollFlags::IN),
        ];
        let timeout = timeout.map(|duration| Timespec {
            tv_sec: Secs::try_from(duration.as_secs()).unwrap_or(Secs::MAX),
            tv_nsec: Nsecs::try_from(duration.subsec_nanos()).unwrap_or_default(),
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
        loop {
            let entry = match reader.next() {
                Ok(entry) => entry,
                Err(Errno::AGAIN) => break,
                Err(_) => break,
            };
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
            let Some(&id) = self.wd_to_folder.get(&entry.wd()) else {
                continue;
            };
            if events.intersects(ReadFlags::DELETE_SELF | ReadFlags::MOVE_SELF | ReadFlags::IGNORED)
            {
                out.push(SourceEvent::Gone(id));
                continue;
            }
            let Some(name) = entry.file_name() else {
                continue;
            };
            let Some(folder) = self.folders.get(&id) else {
                continue;
            };
            if folder
                .names
                .contains(std::ffi::OsStr::from_bytes(name.to_bytes()))
            {
                out.push(SourceEvent::Activity(id));
            }
        }
    }
}
