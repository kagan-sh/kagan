use std::ffi::OsString;
use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};

const LOCK_FILE: &str = "kagan.lock";
const PID_FILE: &str = "kagan.pid";

pub(crate) fn private_data_folder(data_dir: &Path) -> std::io::Result<()> {
    kg_core::private_data_folder(data_dir)?;
    #[cfg(windows)]
    crate::pipe::secure_directory(data_dir)?;
    Ok(())
}

/// The data folder: `KG_DATA_DIR`, else `HOME/.kagan`, else `USERPROFILE/.kagan`.
pub(crate) fn data_dir_from_env() -> Result<PathBuf> {
    data_dir_of(
        std::env::var_os("KG_DATA_DIR"),
        std::env::var_os("HOME"),
        std::env::var_os("USERPROFILE"),
    )
}

pub(crate) fn data_dir_of(
    data: Option<OsString>,
    home: Option<OsString>,
    profile: Option<OsString>,
) -> Result<PathBuf> {
    if let Some(dir) = non_empty(data) {
        return Ok(PathBuf::from(dir));
    }
    let home = non_empty(home)
        .or_else(|| non_empty(profile))
        .context("HOME or USERPROFILE is not set")?;
    Ok(Path::new(&home).join(".kagan"))
}

/// Holds a data folder for one app. A second app on the same folder would run the same threads
/// again and write the same database, so it is refused. The lock ends when the app exits.
/// The lock file itself is never read: Windows blocks reads of a locked range, so the owner's
/// pid goes in `kagan.pid` beside it.
pub(crate) fn lock_data_dir(data_dir: &Path) -> Result<File> {
    let lock = open_lock(data_dir)?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => {
            anyhow::bail!("this data folder is in use by {}", holder_text(data_dir));
        }
        Err(TryLockError::Error(error)) => return Err(error.into()),
    }
    std::fs::write(data_dir.join(PID_FILE), format!("{}\n", std::process::id()))
        .with_context(|| format!("cannot write {PID_FILE}"))?;
    Ok(lock)
}

/// Who holds a data folder, as `pid N`, or `None` when no app holds it. The lock is released at
/// once when it was free.
pub(crate) fn folder_holder(data_dir: &Path) -> Result<Option<String>> {
    match open_lock(data_dir)?.try_lock() {
        Ok(()) => Ok(None),
        Err(TryLockError::WouldBlock) => Ok(Some(holder_text(data_dir))),
        Err(TryLockError::Error(error)) => Err(error.into()),
    }
}

fn open_lock(data_dir: &Path) -> Result<File> {
    private_data_folder(data_dir)?;
    let path = data_dir.join(LOCK_FILE);
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .with_context(|| format!("cannot open {}", path.display()))
}

fn holder_text(data_dir: &Path) -> String {
    std::fs::read_to_string(data_dir.join(PID_FILE))
        .ok()
        .map(|text| text.trim().to_owned())
        .filter(|text| text.parse::<u32>().is_ok())
        .map_or_else(|| "another kagan app".into(), |pid| format!("pid {pid}"))
}

pub(crate) fn non_empty(value: Option<OsString>) -> Option<OsString> {
    value.filter(|value| !value.is_empty())
}
