use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ffi::{OsStr, OsString};
use std::io;
use std::os::fd::{AsFd as _, AsRawFd as _, OwnedFd, RawFd};
use std::ptr;
use std::time::Duration;

use rustix::event::kqueue::{
    Event, EventFilter, EventFlags, UserDefinedFlags, UserFlags, VnodeEvents, kevent, kqueue,
};
use rustix::fs::{AtFlags, Mode, OFlags, fstat, openat, statat};

use crate::{Folder, SourceEvent};

const WAKE_IDENT: usize = 1;

pub(crate) struct Platform {
    kq: OwnedFd,
    folders: BTreeMap<u64, FolderWatch>,
    folder_fds: HashMap<RawFd, u64>,
    file_fds: HashMap<RawFd, u64>,
}

pub(crate) struct Wake {
    kq: OwnedFd,
}

struct FolderWatch {
    names: BTreeSet<OsString>,
    files: BTreeMap<OsString, FileWatch>,
}

struct FileWatch {
    fd: OwnedFd,
    file_id: (u64, u64),
}

pub(crate) fn new() -> io::Result<(Platform, Wake)> {
    let kq = kqueue()?;
    let wake = rustix::io::dup(&kq)?;
    let register = Event::new(
        EventFilter::User {
            ident: WAKE_IDENT.cast_signed(),
            flags: UserFlags::empty(),
            user_flags: UserDefinedFlags::new(0),
        },
        EventFlags::ADD | EventFlags::CLEAR,
        ptr::null_mut(),
    );
    let changes = [register];
    let mut events: [std::mem::MaybeUninit<Event>; 0] = [];
    // SAFETY: the kqueue descriptor is open and the change list names a valid user event.
    unsafe { kevent(&kq, &changes, &mut events, Some(Duration::ZERO)) }?;
    Ok((
        Platform {
            kq,
            folders: BTreeMap::new(),
            folder_fds: HashMap::new(),
            file_fds: HashMap::new(),
        },
        Wake { kq: wake },
    ))
}

impl Wake {
    pub(crate) fn wake(&self) -> io::Result<()> {
        let trigger = Event::new(
            EventFilter::User {
                ident: WAKE_IDENT.cast_signed(),
                flags: UserFlags::TRIGGER,
                user_flags: UserDefinedFlags::new(0),
            },
            EventFlags::empty(),
            ptr::null_mut(),
        );
        let changes = [trigger];
        let mut events: [std::mem::MaybeUninit<Event>; 0] = [];
        // SAFETY: the kqueue descriptor is open and triggers the user event registered in new.
        let _ = unsafe { kevent(&self.kq, &changes, &mut events, Some(Duration::ZERO)) }?;
        Ok(())
    }
}

impl Platform {
    pub(crate) fn add_folder(
        &mut self,
        id: u64,
        folder: &Folder,
        names: &BTreeSet<OsString>,
    ) -> io::Result<()> {
        if self.folders.contains_key(&id) {
            return self.sync_folder(id, folder, names);
        }
        let fd = folder.dir.as_fd().as_raw_fd();
        let vnode = VnodeEvents::WRITE | VnodeEvents::DELETE | VnodeEvents::RENAME;
        self.change(
            EventFilter::Vnode {
                vnode: fd,
                flags: vnode,
            },
            EventFlags::ADD | EventFlags::CLEAR,
        )?;
        self.folders.insert(
            id,
            FolderWatch {
                names: names.clone(),
                files: BTreeMap::new(),
            },
        );
        self.folder_fds.insert(fd, id);
        let result = self.sync_folder(id, folder, names);
        if result.is_err() {
            self.remove_folder(id);
        }
        result
    }

    pub(crate) fn remove_folder(&mut self, id: u64) {
        let Some(watch) = self.folders.remove(&id) else {
            return;
        };
        for (_, file) in watch.files {
            let fd = file.fd.as_raw_fd();
            self.file_fds.remove(&fd);
            let _ = self.delete_event(fd);
        }
        let folder_fd = self
            .folder_fds
            .iter()
            .find_map(|(&fd, &folder)| (folder == id).then_some(fd));
        if let Some(fd) = folder_fd {
            self.folder_fds.remove(&fd);
            let _ = self.delete_event(fd);
        }
    }

    pub(crate) fn wait(&mut self, timeout: Option<Duration>) -> io::Result<Vec<SourceEvent>> {
        let changes: [Event; 0] = [];
        let mut events = [const { std::mem::MaybeUninit::<Event>::uninit() }; 64];
        // SAFETY: the kqueue descriptor is open and the event buffer is writable.
        let (ready, _) = unsafe { kevent(&self.kq, &changes, &mut events, timeout) }?;
        let mut out = Vec::new();
        for event in ready.iter() {
            let flags = event.flags();
            let EventFilter::Vnode {
                vnode,
                flags: vnode_events,
            } = event.filter()
            else {
                continue;
            };
            if let Some(&folder) = self.folder_fds.get(&vnode) {
                if vnode_events.intersects(VnodeEvents::DELETE | VnodeEvents::RENAME)
                    || flags.contains(EventFlags::EOF)
                {
                    out.push(SourceEvent::Gone(folder));
                } else {
                    out.push(SourceEvent::Activity(folder));
                }
            } else if let Some(&folder) = self.file_fds.get(&vnode) {
                out.push(SourceEvent::Activity(folder));
            }
        }
        Ok(out)
    }

    fn sync_folder(
        &mut self,
        id: u64,
        folder: &Folder,
        names: &BTreeSet<OsString>,
    ) -> io::Result<()> {
        let removed: Vec<OsString> = {
            let Some(watch) = self.folders.get_mut(&id) else {
                return Ok(());
            };
            watch.names.clone_from(names);
            watch
                .files
                .keys()
                .filter(|name| !names.contains(*name))
                .cloned()
                .collect()
        };
        for name in removed {
            self.remove_file(id, &name);
        }
        for name in names {
            self.sync_file(id, &folder.dir, name)?;
        }
        Ok(())
    }

    fn sync_file(&mut self, id: u64, dir: &std::fs::File, name: &OsStr) -> io::Result<()> {
        let current = statat(dir, name, AtFlags::SYMLINK_NOFOLLOW)
            .ok()
            .map(|stat| file_id(&stat));
        let held = self
            .folders
            .get(&id)
            .and_then(|watch| watch.files.get(name))
            .map(|file| file.file_id);
        if current == held {
            return Ok(());
        }
        let Some(current) = current else {
            self.remove_file(id, name);
            return Ok(());
        };
        let evonly = OFlags::from_bits_retain(u32::try_from(libc::O_EVTONLY).unwrap_or_default());
        let flags = OFlags::NOFOLLOW | OFlags::CLOEXEC | evonly;
        let Ok(fd) = openat(dir, name, flags, Mode::empty()) else {
            self.remove_file(id, name);
            return Ok(());
        };
        let Ok(stat) = fstat(&fd) else {
            return Ok(());
        };
        let opened_id = file_id(&stat);
        if opened_id != current {
            return Ok(());
        }
        let raw = fd.as_raw_fd();
        let vnode = VnodeEvents::WRITE
            | VnodeEvents::EXTEND
            | VnodeEvents::ATTRIBUTES
            | VnodeEvents::DELETE
            | VnodeEvents::RENAME;
        self.change(
            EventFilter::Vnode {
                vnode: raw,
                flags: vnode,
            },
            EventFlags::ADD | EventFlags::CLEAR,
        )?;
        let old = self.folders.get_mut(&id).and_then(|watch| {
            watch.files.insert(
                name.to_os_string(),
                FileWatch {
                    fd,
                    file_id: opened_id,
                },
            )
        });
        self.file_fds.insert(raw, id);
        if let Some(old) = old {
            let old_raw = old.fd.as_raw_fd();
            self.file_fds.remove(&old_raw);
            let _ = self.delete_event(old_raw);
        }
        Ok(())
    }

    fn remove_file(&mut self, id: u64, name: &OsStr) {
        let file = self
            .folders
            .get_mut(&id)
            .and_then(|watch| watch.files.remove(name));
        if let Some(file) = file {
            let fd = file.fd.as_raw_fd();
            self.file_fds.remove(&fd);
            let _ = self.delete_event(fd);
        }
    }

    fn change(&self, filter: EventFilter, flags: EventFlags) -> io::Result<()> {
        let event = Event::new(filter, flags, ptr::null_mut());
        let changes = [event];
        let mut events: [std::mem::MaybeUninit<Event>; 0] = [];
        // SAFETY: the kqueue descriptor is open and the change list holds one valid event.
        let _ = unsafe { kevent(&self.kq, &changes, &mut events, Some(Duration::ZERO)) }?;
        Ok(())
    }

    fn delete_event(&self, fd: RawFd) -> io::Result<()> {
        let event = Event::new(
            EventFilter::Vnode {
                vnode: fd,
                flags: VnodeEvents::empty(),
            },
            EventFlags::DELETE,
            ptr::null_mut(),
        );
        let changes = [event];
        let mut events: [std::mem::MaybeUninit<Event>; 0] = [];
        // SAFETY: the kqueue descriptor is open and the change list names an event to remove.
        let _ = unsafe { kevent(&self.kq, &changes, &mut events, Some(Duration::ZERO)) }?;
        Ok(())
    }
}

fn file_id(stat: &rustix::fs::Stat) -> (u64, u64) {
    (u64::try_from(stat.st_dev).unwrap_or_default(), stat.st_ino)
}
