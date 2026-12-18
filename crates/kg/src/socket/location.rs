use std::io;

use crate::local_socket::{Listener, bind};

#[cfg(unix)]
use crate::local_socket::Stream;

#[cfg(unix)]
use kg_domain::SOCKET_PATH_MAX;

pub(crate) fn non_empty(value: Option<std::ffi::OsString>) -> Option<std::ffi::OsString> {
    value.filter(|value| !value.is_empty())
}

fn socket_id(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};

    kg_domain::hex::encode(&Sha256::digest(bytes))
}

#[cfg(unix)]
fn os_bytes(value: &std::ffi::OsStr) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;
    value.as_bytes().to_vec()
}

#[cfg(windows)]
fn os_bytes(value: &std::ffi::OsStr) -> Vec<u8> {
    use std::os::windows::ffi::OsStrExt;
    value.encode_wide().flat_map(u16::to_le_bytes).collect()
}

/// Where the socket is: `KG_SOCKET` when set, else beside `KG_DATA_DIR` when that is set, else
/// the default place for this user.
#[cfg(unix)]
pub(crate) fn location() -> io::Result<std::ffi::OsString> {
    use std::path::PathBuf;

    if let Some(socket) = non_empty(std::env::var_os("KG_SOCKET")) {
        return Ok(socket);
    }
    if let Some(data) = non_empty(std::env::var_os("KG_DATA_DIR")) {
        let data = std::path::absolute(data)?;
        return Ok(socket_beside(&data));
    }
    let dir = if let Some(runtime) = non_empty(std::env::var_os("XDG_RUNTIME_DIR")) {
        PathBuf::from(runtime).join("kagan")
    } else {
        let home = non_empty(std::env::var_os("HOME"))
            .map(PathBuf::from)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "HOME is not set"))?;
        if cfg!(target_os = "macos") {
            home.join("Library/Application Support/kagan")
        } else {
            non_empty(std::env::var_os("XDG_DATA_HOME"))
                .map_or_else(|| home.join(".local/share"), PathBuf::from)
                .join("kagan")
        }
    };
    location_in(&dir)
}

#[cfg(unix)]
fn socket_beside(dir: &std::path::Path) -> std::ffi::OsString {
    let direct = dir.join("kg.sock");
    if direct.as_os_str().len() <= SOCKET_PATH_MAX {
        return direct.into_os_string();
    }
    let id = socket_id(&os_bytes(dir.as_os_str()));
    format!("/tmp/kagan-{id}/kg.sock").into()
}

#[cfg(unix)]
fn ensure_directory(dir: &std::path::Path) -> io::Result<()> {
    use std::{
        fs,
        os::unix::fs::{DirBuilderExt, PermissionsExt},
    };

    if dir.is_dir() {
        return Ok(());
    }
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    Ok(())
}

#[cfg(unix)]
pub(crate) fn location_in(dir: &std::path::Path) -> io::Result<std::ffi::OsString> {
    use std::{
        fs,
        os::unix::fs::{MetadataExt as _, PermissionsExt},
    };

    ensure_directory(dir)?;
    let meta = fs::symlink_metadata(dir)?;
    if meta.file_type().is_symlink() || !meta.is_dir() || meta.uid() != effective_uid() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the socket folder is not ours",
        ));
    }
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    Ok(dir.join("kg.sock").into_os_string())
}

#[cfg(unix)]
pub(crate) fn name(location: &std::ffi::OsStr) -> io::Result<&std::ffi::OsStr> {
    if location.len() > SOCKET_PATH_MAX {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "the socket path is {} bytes and the limit is {SOCKET_PATH_MAX}; set KG_SOCKET to a shorter path",
                location.len()
            ),
        ));
    }
    Ok(location)
}

#[cfg(windows)]
pub(crate) fn location() -> io::Result<std::ffi::OsString> {
    if let Some(socket) = non_empty(std::env::var_os("KG_SOCKET")) {
        return Ok(socket);
    }
    if let Some(data) = non_empty(std::env::var_os("KG_DATA_DIR")) {
        let data = std::path::absolute(data)?;
        return Ok(format!("kagan-{}", socket_id(&os_bytes(data.as_os_str()))).into());
    }
    let user = std::env::var("USERNAME").unwrap_or_default();
    Ok(format!("kagan-{user}").into())
}

#[cfg(windows)]
pub(crate) fn name(location: &std::ffi::OsStr) -> io::Result<&std::ffi::OsStr> {
    if location.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the socket name is empty",
        ));
    }
    Ok(location)
}

/// Checks a `/tmp/kagan-<id>` folder before a client connects to it.
#[cfg(unix)]
pub(crate) fn before_connect(location: &std::ffi::OsStr) -> io::Result<()> {
    trust_fallback(std::path::Path::new(location))
}

/// Listens on `location`. A leftover socket file is removed only when it is a socket we own,
/// inside a folder we own. Anything else is left in place.
pub(crate) fn open(location: &std::ffi::OsStr) -> io::Result<Option<Listener>> {
    #[cfg(unix)]
    {
        open_unix(location)
    }
    #[cfg(not(unix))]
    bind(name(location)?)
}

#[cfg(unix)]
fn open_unix(location: &std::ffi::OsStr) -> io::Result<Option<Listener>> {
    use std::os::unix::fs::PermissionsExt as _;

    let path = std::path::Path::new(location);
    if fallback_socket(path) {
        trust_fallback(path)?;
    } else {
        let parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or(std::path::Path::new("."));
        socket_folder(parent)?;
    }
    let bound = name(location)?;
    if Stream::connect(bound).is_ok() {
        return Ok(None);
    }
    reclaim_stale(path)?;
    let listener = {
        let _umask = Umask::owner_only();
        bind(bound)?
    };
    if listener.is_some() {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(listener)
}

// A socket the person named must sit in a folder only this user can open, wherever it is.
// The data folder's own mode is the data folder's job, so its own socket is not checked here.
#[cfg(unix)]
fn socket_folder(parent: &std::path::Path) -> io::Result<()> {
    ensure_directory(parent)?;
    if non_empty(std::env::var_os("KG_SOCKET")).is_none() {
        return Ok(());
    }
    private_dir(&std::fs::symlink_metadata(parent)?)
}

#[cfg(unix)]
fn fallback_socket(path: &std::path::Path) -> bool {
    path.file_name().is_some_and(|name| name == "kg.sock")
        && path.parent().is_some_and(fallback_dir)
}

#[cfg(unix)]
fn fallback_dir(dir: &std::path::Path) -> bool {
    let Some(name) = dir.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    dir.parent() == Some(std::path::Path::new("/tmp"))
        && name.starts_with("kagan-")
        && name.len() == "kagan-".len() + 64
}

#[cfg(unix)]
fn trust_fallback(path: &std::path::Path) -> io::Result<()> {
    if !fallback_socket(path) {
        return Ok(());
    }
    let Some(dir) = path.parent() else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "socket has no folder",
        ));
    };
    match std::fs::symlink_metadata(dir) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => create_private(dir),
        Err(error) => Err(error),
        Ok(meta) => private_dir(&meta),
    }
}

#[cfg(unix)]
fn create_private(dir: &std::path::Path) -> io::Result<()> {
    use std::{
        fs,
        os::unix::fs::{DirBuilderExt, PermissionsExt},
    };

    let created = {
        let _umask = Umask::owner_only();
        fs::DirBuilder::new().mode(0o700).create(dir)
    };
    match created {
        Ok(()) => {
            fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
            private_dir(&fs::symlink_metadata(dir)?)
        }
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            private_dir(&fs::symlink_metadata(dir)?)
        }
        Err(error) => Err(error),
    }
}

#[cfg(unix)]
fn private_dir(metadata: &std::fs::Metadata) -> io::Result<()> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    if metadata.file_type().is_symlink()
        || !metadata.is_dir()
        || metadata.uid() != effective_uid()
        || metadata.permissions().mode() & 0o777 != 0o700
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the socket folder is not private",
        ));
    }
    Ok(())
}

#[cfg(unix)]
fn reclaim_stale(path: &std::path::Path) -> io::Result<()> {
    use std::os::unix::fs::{FileTypeExt, MetadataExt};

    let meta = match std::fs::symlink_metadata(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
        Ok(meta) => meta,
    };
    let kind = meta.file_type();
    if kind.is_symlink() || !kind.is_socket() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "kg.sock is not a socket",
        ));
    }
    if meta.uid() != effective_uid() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "kg.sock is owned by someone else",
        ));
    }
    // A bare `kg.sock` has an empty parent. The working directory is that folder.
    let dir = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."));
    let dir_meta = std::fs::symlink_metadata(dir)?;
    if dir_meta.file_type().is_symlink() || !dir_meta.is_dir() || dir_meta.uid() != effective_uid()
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the socket folder is not ours",
        ));
    }
    if fallback_dir(dir) {
        private_dir(&dir_meta)?;
    }
    std::fs::remove_file(path)
}

#[cfg(unix)]
pub(crate) fn effective_uid() -> u32 {
    // SAFETY: `geteuid` only reads this process's credential and cannot fail.
    unsafe { libc::geteuid() }
}

#[cfg(unix)]
struct Umask(libc::mode_t);

#[cfg(unix)]
impl Umask {
    fn owner_only() -> Self {
        // SAFETY: `umask` is process-wide. This sets and returns the previous mask, and Drop restores it before anything else is created.
        Self(unsafe { libc::umask(0o077) })
    }
}

#[cfg(unix)]
impl Drop for Umask {
    fn drop(&mut self) {
        // SAFETY: restores the mask that the matching constructor replaced.
        unsafe { libc::umask(self.0) };
    }
}
