use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ffi::{OsStr, OsString};
use std::io;
use std::os::fd::{AsFd as _, AsRawFd as _, OwnedFd, RawFd};
use std::ptr;
use std::time::Duration;

use rustix::event::kqueue::{
    Event, EventFilter, EventFlags, UserDefinedFlags, UserFlags, VnodeEvents, kevent, kqueue,
};
use rustix::fs::{AtFlags, FileType, Mode, OFlags, fstat, openat, statat};

use crate::source::{Filter, Folder, Snapshot, SourceEvent};

const WAKE_IDENT: usize = 1;
const SYNC_ATTEMPTS: usize = 4;
const MAX_FILE_WATCHES: usize = 512;

pub(crate) struct Platform {
    kq: OwnedFd,
    folders: BTreeMap<u64, FolderWatch>,
    folder_fds: HashMap<RawFd, u64>,
    file_fds: HashMap<RawFd, u64>,
    #[cfg(test)]
    after_stat: Option<Box<dyn Fn() + Send>>,
}

pub(crate) struct Wake {
    kq: OwnedFd,
}

struct FolderWatch {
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
            #[cfg(test)]
            after_stat: None,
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
        filter: &Filter,
        entries: Option<&Snapshot>,
    ) -> io::Result<()> {
        if self.folders.contains_key(&id) {
            return self.sync_folder(id, folder, filter, entries);
        }
        let fd = folder.dir.as_fd().as_raw_fd();
        let vnode = VnodeEvents::WRITE | VnodeEvents::DELETE | VnodeEvents::RENAME;
        self.apply(&[Event::new(
            EventFilter::Vnode {
                vnode: fd,
                flags: vnode,
            },
            EventFlags::ADD | EventFlags::CLEAR,
            ptr::null_mut(),
        )])?;
        self.folders.insert(
            id,
            FolderWatch {
                files: BTreeMap::new(),
            },
        );
        self.folder_fds.insert(fd, id);
        let result = self.sync_folder(id, folder, filter, entries);
        if result.is_err() {
            self.remove_folder(id);
        }
        result
    }

    pub(crate) fn remove_folder(&mut self, id: u64) {
        let Some(watch) = self.folders.remove(&id) else {
            return;
        };
        let mut changes = Vec::new();
        let mut retired = Vec::new();
        for (_, file) in watch.files {
            let fd = file.fd.as_raw_fd();
            self.file_fds.remove(&fd);
            changes.push(delete_event(fd));
            retired.push(file.fd);
        }
        let folder_fd = self
            .folder_fds
            .iter()
            .find_map(|(&fd, &folder)| (folder == id).then_some(fd));
        if let Some(fd) = folder_fd {
            self.folder_fds.remove(&fd);
            changes.push(delete_event(fd));
        }
        let _ = self.apply(&changes);
        drop(retired);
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
        filter: &Filter,
        entries: Option<&Snapshot>,
    ) -> io::Result<()> {
        let names: BTreeSet<OsString> = match filter {
            Filter::Names(names) => names.clone(),
            Filter::All => match entries {
                Some(entries) => entries.keys().cloned().collect(),
                None => crate::host_fs::entry_names(folder)?.into_iter().collect(),
            },
        };
        let mut changes = Vec::new();
        let mut retired = Vec::new();
        let removed: Vec<OsString> = {
            let Some(watch) = self.folders.get_mut(&id) else {
                return Ok(());
            };
            watch
                .files
                .keys()
                .filter(|name| !names.contains(*name))
                .cloned()
                .collect()
        };
        for name in removed {
            self.remove_file(id, &name, &mut changes, &mut retired);
        }
        for name in names {
            self.sync_file(id, &folder.dir, &name, &mut changes, &mut retired)?;
        }
        let result = self.apply(&changes);
        drop(retired);
        result
    }

    fn sync_file(
        &mut self,
        id: u64,
        dir: &std::fs::File,
        name: &OsStr,
        changes: &mut Vec<Event>,
        retired: &mut Vec<OwnedFd>,
    ) -> io::Result<()> {
        for _ in 0..SYNC_ATTEMPTS {
            let current = statat(dir, name, AtFlags::SYMLINK_NOFOLLOW)
                .ok()
                .map(|stat| file_id(&stat));
            #[cfg(test)]
            if let Some(after_stat) = self.after_stat.as_ref() {
                after_stat();
            }
            let held = self
                .folders
                .get(&id)
                .and_then(|watch| watch.files.get(name))
                .map(|file| file.file_id);
            if current == held {
                return Ok(());
            }
            if held.is_none() && self.file_fds.len() >= MAX_FILE_WATCHES {
                return Ok(());
            }
            let Some(current) = current else {
                self.remove_file(id, name, changes, retired);
                return Ok(());
            };
            if let Ok(stat) = statat(dir, name, AtFlags::SYMLINK_NOFOLLOW) {
                let kind = FileType::from_raw_mode(stat.st_mode);
                if !kind.is_file() && !kind.is_dir() {
                    self.remove_file(id, name, changes, retired);
                    return Ok(());
                }
            }
            let evonly =
                OFlags::from_bits_retain(u32::try_from(libc::O_EVTONLY).unwrap_or_default());
            let flags = OFlags::NOFOLLOW | OFlags::CLOEXEC | evonly;
            let Ok(fd) = openat(dir, name, flags, Mode::empty()) else {
                self.remove_file(id, name, changes, retired);
                return Ok(());
            };
            let Ok(stat) = fstat(&fd) else {
                continue;
            };
            let opened_id = file_id(&stat);
            if opened_id != current {
                continue;
            }
            let raw = fd.as_raw_fd();
            let vnode = VnodeEvents::WRITE
                | VnodeEvents::EXTEND
                | VnodeEvents::ATTRIBUTES
                | VnodeEvents::DELETE
                | VnodeEvents::RENAME;
            changes.push(Event::new(
                EventFilter::Vnode {
                    vnode: raw,
                    flags: vnode,
                },
                EventFlags::ADD | EventFlags::CLEAR,
                ptr::null_mut(),
            ));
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
                changes.push(delete_event(old_raw));
                retired.push(old.fd);
            }
            return Ok(());
        }
        self.remove_file(id, name, changes, retired);
        Err(io::Error::other(
            "file kept changing while arming its watch",
        ))
    }

    fn remove_file(
        &mut self,
        id: u64,
        name: &OsStr,
        changes: &mut Vec<Event>,
        retired: &mut Vec<OwnedFd>,
    ) {
        let file = self
            .folders
            .get_mut(&id)
            .and_then(|watch| watch.files.remove(name));
        if let Some(file) = file {
            let fd = file.fd.as_raw_fd();
            self.file_fds.remove(&fd);
            changes.push(delete_event(fd));
            retired.push(file.fd);
        }
    }

    fn apply(&self, changes: &[Event]) -> io::Result<()> {
        if changes.is_empty() {
            return Ok(());
        }
        let mut events: [std::mem::MaybeUninit<Event>; 0] = [];
        // SAFETY: the kqueue descriptor is open and the change list holds valid events.
        let _ = unsafe { kevent(&self.kq, changes, &mut events, Some(Duration::ZERO)) }?;
        Ok(())
    }
}

fn delete_event(fd: RawFd) -> Event {
    Event::new(
        EventFilter::Vnode {
            vnode: fd,
            flags: VnodeEvents::empty(),
        },
        EventFlags::DELETE,
        ptr::null_mut(),
    )
}

fn file_id(stat: &rustix::fs::Stat) -> (u64, u64) {
    (u64::try_from(stat.st_dev).unwrap_or_default(), stat.st_ino)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::ffi::OsString;
    use std::fs::{self, File, OpenOptions};
    use std::io::Write as _;
    use std::path::PathBuf;
    use std::time::Duration;

    use crate::source::{Filter, Folder, SourceEvent};

    use super::new;

    fn note_folder() -> (tempfile::TempDir, PathBuf, Folder, Filter) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("note.txt");
        fs::write(&path, "one").unwrap();
        let folder = Folder {
            path: dir.path().to_path_buf(),
            dir: File::open(dir.path()).unwrap(),
        };
        let names = BTreeSet::from([OsString::from("note.txt")]);
        (dir, path, folder, Filter::Names(names))
    }

    #[test]
    fn a_file_replaced_between_stat_and_open_is_still_watched() {
        let (dir, path, folder, names) = note_folder();
        let (mut platform, _wake) = new().unwrap();
        platform.add_folder(0, &folder, &names, None).unwrap();

        let replacement = dir.path().join("replacement.txt");
        fs::write(&replacement, "two").unwrap();
        let replaced = std::sync::atomic::AtomicBool::new(false);
        let race_path = path.clone();
        platform.after_stat = Some(Box::new(move || {
            if replaced.swap(true, std::sync::atomic::Ordering::SeqCst) {
                return;
            }
            let temp = race_path.with_extension("race");
            fs::write(&temp, "three").unwrap();
            fs::rename(&temp, &race_path).unwrap();
        }));
        fs::rename(&replacement, &path).unwrap();
        platform.add_folder(0, &folder, &names, None).unwrap();
        platform.after_stat = None;

        loop {
            let events = platform.wait(Some(Duration::ZERO)).unwrap();
            if events.is_empty() {
                break;
            }
        }

        let mut open = OpenOptions::new().append(true).open(&path).unwrap();
        open.write_all(b"four").unwrap();
        drop(open);

        let events = platform.wait(Some(Duration::from_millis(500))).unwrap();
        assert!(
            events
                .iter()
                .any(|event| matches!(event, SourceEvent::Activity(0))),
            "no file watch event"
        );
    }

    #[test]
    fn a_file_replaced_on_every_attempt_ends_with_an_error() {
        let (_dir, path, folder, names) = note_folder();
        let (mut platform, _wake) = new().unwrap();
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_hook = std::sync::Arc::clone(&stop);
        let race_path = path.clone();
        platform.after_stat = Some(Box::new(move || {
            if stop_hook.load(std::sync::atomic::Ordering::SeqCst) {
                return;
            }
            let temp = race_path.with_extension("race");
            fs::write(&temp, "two").unwrap();
            fs::rename(&temp, &race_path).unwrap();
        }));
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let result = platform.add_folder(0, &folder, &names, None);
            let _ = sender.send((result, platform));
        });
        let Ok((result, platform)) = receiver.recv_timeout(Duration::from_secs(2)) else {
            stop.store(true, std::sync::atomic::Ordering::SeqCst);
            panic!("sync_file kept retrying without a bound");
        };
        assert!(result.is_err(), "sync_file reported success on exhaustion");
        assert!(platform.folders.is_empty());
        assert!(platform.file_fds.is_empty());
    }

    #[test]
    fn filter_all_caps_per_file_descriptors() {
        let dir = tempfile::tempdir().unwrap();
        for index in 0..super::MAX_FILE_WATCHES + 8 {
            fs::write(dir.path().join(format!("f{index}")), "x").unwrap();
        }
        let folder = Folder {
            path: dir.path().to_path_buf(),
            dir: File::open(dir.path()).unwrap(),
        };
        let (mut platform, _wake) = new().unwrap();
        platform.add_folder(0, &folder, &Filter::All, None).unwrap();
        assert_eq!(
            platform.folders.get(&0).unwrap().files.len(),
            super::MAX_FILE_WATCHES
        );
        assert_eq!(platform.file_fds.len(), super::MAX_FILE_WATCHES);
    }

    #[test]
    fn filter_all_uses_the_supplied_snapshot_instead_of_rescanning() {
        let (dir, _path, folder, _names) = note_folder();
        fs::write(dir.path().join("second.txt"), "two").unwrap();
        let full = crate::folder::snapshot(&folder);
        assert_eq!(full.len(), 2);
        let mut partial = full;
        partial.remove(&OsString::from("second.txt"));
        let (mut platform, _wake) = new().unwrap();
        platform
            .add_folder(0, &folder, &Filter::All, Some(&partial))
            .unwrap();
        let watched = &platform.folders.get(&0).unwrap().files;
        assert_eq!(watched.len(), 1);
        assert!(watched.contains_key(&OsString::from("note.txt")));
    }
}
