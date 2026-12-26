use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io;
use std::path::Path;
use std::time::Duration;

use crate::source::{Filter, Fingerprint, Folder, SourceEvent};

pub(crate) struct Platform;
pub(crate) struct Wake;

fn unsupported() -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        "file watching is not available on this platform",
    )
}

pub(crate) fn new() -> io::Result<(Platform, Wake)> {
    Err(unsupported())
}

impl Platform {
    pub(crate) fn add_folder(
        &mut self,
        _id: u64,
        _folder: &Folder,
        _filter: &Filter,
        _entries: Option<&crate::source::Snapshot>,
    ) -> io::Result<()> {
        let _ = self;
        Err(unsupported())
    }

    pub(crate) fn remove_folder(&mut self, _id: u64) {
        let _ = self;
    }

    pub(crate) fn wait(&mut self, _timeout: Option<Duration>) -> io::Result<Vec<SourceEvent>> {
        let _ = self;
        Err(unsupported())
    }
}

impl Wake {
    pub(crate) fn wake(&self) -> io::Result<()> {
        let _ = self;
        Err(unsupported())
    }
}

pub(crate) fn open_folder(_root: &File, _relative: &Path, _absolute: &Path) -> io::Result<Folder> {
    Err(unsupported())
}

pub(crate) fn fingerprint(_folder: &Folder, _name: &OsStr) -> Option<Fingerprint> {
    None
}

pub(crate) fn entry_names(_folder: &Folder) -> io::Result<Vec<OsString>> {
    Err(unsupported())
}
