use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
#[cfg(any(unix, windows))]
use std::fs::File;
use std::path::PathBuf;

#[derive(Debug)]
pub struct Folder {
    pub(crate) path: PathBuf,
    #[cfg(any(unix, windows))]
    pub(crate) dir: File,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Fingerprint {
    pub(crate) dev: u64,
    pub(crate) ino: u64,
    pub(crate) size: u64,
    pub(crate) mtime_ns: i128,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct WatchId(pub(crate) u64);

pub(crate) enum SourceEvent {
    Activity(u64),
    Gone(u64),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Filter {
    Names(BTreeSet<OsString>),
    All,
}

pub(crate) type Snapshot = BTreeMap<OsString, Fingerprint>;
