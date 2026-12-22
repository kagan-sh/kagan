use std::ffi::OsString;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::SyncSender;

use crate::folder::FolderNotify;
use crate::source::{Fingerprint, Folder, WatchId};

#[derive(Debug)]
pub struct Change {
    pub path: PathBuf,
    pub ended: bool,
}

pub type Notify = Arc<dyn Fn(Change) + Send + Sync>;

pub(crate) struct Registration {
    pub(crate) id: WatchId,
    pub(crate) notify: Notify,
    pub(crate) baseline: Option<Fingerprint>,
}

pub(crate) enum Command {
    Watch {
        folder: Folder,
        target: Target,
        reply: SyncSender<io::Result<WatchId>>,
    },
    Unwatch {
        id: WatchId,
        reply: SyncSender<()>,
    },
    Shutdown,
}

pub(crate) enum Target {
    File { name: OsString, notify: Notify },
    Folder(FolderNotify),
}
