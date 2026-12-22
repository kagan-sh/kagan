use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Component, Path};

use rustix::fs::{AtFlags, Mode, OFlags, openat, statat};

use crate::source::{Fingerprint, Folder};

pub(crate) fn open_folder(root: &File, relative: &Path, absolute: &Path) -> io::Result<Folder> {
    let mut current = OwnedFd::from(root.try_clone()?);
    for component in relative.components() {
        match component {
            Component::Normal(part) => {
                current = openat(
                    &current,
                    part,
                    OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                    Mode::empty(),
                )?;
            }
            Component::CurDir => {}
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "the watch folder path leaves its root",
                ));
            }
        }
    }
    Ok(Folder {
        path: absolute.to_path_buf(),
        dir: File::from(current),
    })
}

pub(crate) fn fingerprint(folder: &Folder, name: &OsStr) -> Option<Fingerprint> {
    let stat = statat(&folder.dir, name, AtFlags::SYMLINK_NOFOLLOW).ok()?;
    Some(Fingerprint {
        dev: u64::try_from(i128::from(stat.st_dev)).unwrap_or_default(),
        ino: stat.st_ino,
        size: u64::try_from(stat.st_size).unwrap_or_default(),
        mtime_ns: i128::from(stat.st_mtime) * 1_000_000_000 + i128::from(stat.st_mtime_nsec),
    })
}

pub(crate) fn entry_names(folder: &Folder) -> io::Result<Vec<OsString>> {
    let mut dir = rustix::fs::Dir::read_from(&folder.dir)?;
    let mut names = Vec::new();
    while let Some(entry) = dir.read() {
        let entry = entry?;
        let name = entry.file_name().to_bytes();
        if name == b"." || name == b".." {
            continue;
        }
        names.push(OsString::from(OsStr::from_bytes(name)));
    }
    Ok(names)
}
