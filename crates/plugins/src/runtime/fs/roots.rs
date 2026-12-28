use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use cap_std::ambient_authority;
use cap_std::fs::Dir;

#[derive(Debug, thiserror::Error)]
pub(crate) enum Error {
    #[error("{} is not a granted folder", .0.display())]
    NotGranted(PathBuf),
    #[error("{} is not a directory", .0.display())]
    NotDirectory(PathBuf),
    #[error("{} changed while it was opened", .0.display())]
    Changed(PathBuf),
    #[error("{0}")]
    IoMessage(std::io::Error),
}

impl From<std::io::Error> for Error {
    fn from(source: std::io::Error) -> Self {
        Self::IoMessage(source)
    }
}

pub(crate) struct Root {
    pub(crate) dir: Dir,
    pub(crate) path: PathBuf,
}

pub(crate) struct Held {
    pub(crate) read: Arc<Vec<Root>>,
    pub(crate) data: Result<Arc<Root>, String>,
}

pub(crate) struct Opened<'a> {
    pub(crate) dir: &'a Dir,
    pub(crate) relative: PathBuf,
    pub(crate) absolute: PathBuf,
}

impl Held {
    pub(crate) fn open(read_roots: &[PathBuf], data: &Path, mut fail: impl FnMut(&Error)) -> Self {
        let read = Arc::new(open_roots(read_roots, &mut fail));
        let data = hold(data).map(Arc::new).map_err(|error| {
            fail(&error);
            error.to_string()
        });
        Self { read, data }
    }
}

pub(crate) fn open_roots(roots: &[PathBuf], mut fail: impl FnMut(&Error)) -> Vec<Root> {
    let mut opened = Vec::new();
    for root in roots {
        match hold(root) {
            Ok(root) => opened.push(root),
            Err(error) => fail(&error),
        }
    }
    opened
}

pub(crate) fn hold(root: &Path) -> Result<Root, Error> {
    let path = dunce::canonicalize(root)?;
    let marked = directory_key(&path)?;
    let dir = open_grant(&path)?;
    let opened = held_key(&dir)?;
    if marked != opened {
        return Err(Error::Changed(path));
    }
    Ok(Root { dir, path })
}

pub(crate) fn accept<'a>(roots: &'a [Root], path: &Path) -> Result<Opened<'a>, Error> {
    for root in roots {
        let Some((relative, absolute)) = relative_inside(&root.path, path) else {
            continue;
        };
        return Ok(Opened {
            dir: &root.dir,
            relative,
            absolute,
        });
    }
    Err(Error::NotGranted(path.to_path_buf()))
}

pub(crate) fn relative_inside(root: &Path, path: &Path) -> Option<(PathBuf, PathBuf)> {
    let resolved = normalize(&resolved_path(path)?);
    let relative = resolved.strip_prefix(root).ok()?.to_path_buf();
    if relative
        .components()
        .any(|component| !matches!(component, Component::Normal(_) | Component::CurDir))
    {
        return None;
    }
    let relative = if relative.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        relative
    };
    let absolute = if relative == Path::new(".") {
        root.to_path_buf()
    } else {
        root.join(&relative)
    };
    Some((relative, absolute))
}

fn open_grant(path: &Path) -> Result<Dir, Error> {
    Dir::open_ambient_dir(path, ambient_authority()).map_err(Error::IoMessage)
}

#[cfg(unix)]
fn directory_key(path: &Path) -> Result<(u64, u64), Error> {
    use std::os::unix::fs::MetadataExt;
    let marked = std::fs::symlink_metadata(path)?;
    if !real_directory(&marked) {
        return Err(Error::NotDirectory(path.to_path_buf()));
    }
    Ok((marked.dev(), marked.ino()))
}

#[cfg(unix)]
fn held_key(dir: &Dir) -> std::io::Result<(u64, u64)> {
    use std::os::fd::{AsFd, OwnedFd};
    use std::os::unix::fs::MetadataExt;
    let owned: OwnedFd = dir.as_fd().try_clone_to_owned()?;
    let opened = std::fs::File::from(owned).metadata()?;
    Ok((opened.dev(), opened.ino()))
}

#[cfg(windows)]
fn directory_key(path: &Path) -> Result<(u32, u64), Error> {
    let file = open_no_follow(path)?;
    let marked = file.metadata()?;
    if !real_directory(&marked) {
        return Err(Error::NotDirectory(path.to_path_buf()));
    }
    Ok(file_key(&file)?)
}

#[cfg(windows)]
fn open_no_follow(path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    };
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

#[cfg(windows)]
fn held_key(dir: &Dir) -> std::io::Result<(u32, u64)> {
    use std::os::windows::io::{AsHandle, OwnedHandle};
    let owned: OwnedHandle = dir.as_handle().try_clone_to_owned()?;
    file_key(&std::fs::File::from(owned))
}

#[cfg(windows)]
fn file_key(file: &std::fs::File) -> std::io::Result<(u32, u64)> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
    };
    // SAFETY: every field is a plain integer, so zero is a valid out-parameter.
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: `info` is initialized and the handle belongs to `file`.
    let ok = unsafe { GetFileInformationByHandle(file.as_raw_handle(), &raw mut info) };
    if ok == 0 {
        return Err(std::io::Error::last_os_error());
    }
    let index = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
    Ok((info.dwVolumeSerialNumber, index))
}

fn real_directory(metadata: &std::fs::Metadata) -> bool {
    metadata.is_dir() && !metadata.file_type().is_symlink()
}

fn resolved_path(path: &Path) -> Option<PathBuf> {
    let mut tail = Vec::new();
    let mut current = path.to_path_buf();
    let resolved = loop {
        if let Ok(real) = dunce::canonicalize(&current) {
            break real;
        }
        let name = current.file_name()?.to_os_string();
        if !current.pop() {
            return None;
        }
        tail.push(name);
    };
    tail.reverse();
    let mut out = resolved;
    out.extend(tail);
    Some(out)
}

fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use super::{hold, open_roots};

    #[test]
    fn a_file_is_not_a_directory_grant() {
        let sandbox = tempfile::tempdir().unwrap();
        let file = sandbox.path().join("note.txt");
        std::fs::write(&file, "secret-file").unwrap();
        let Err(error) = hold(&file) else {
            panic!("a file opened as a directory");
        };
        assert!(matches!(&error, super::Error::NotDirectory(_)), "{error}");
        let error = error.to_string();
        assert!(error.contains("is not a directory"), "{error}");
        assert!(!error.contains("secret-file"), "{error}");
    }

    #[test]
    fn a_root_that_fails_to_open_is_written_to_the_plugin_log() {
        let data = tempfile::tempdir().unwrap();
        let missing = data.path().join("missing");
        let id = kg_domain::PluginId("dev.test.echo".into());
        let Err(reason) = hold(&missing) else {
            panic!("missing folder opened");
        };
        let roots = open_roots(std::slice::from_ref(&missing), |error| {
            crate::log(
                data.path(),
                &id,
                crate::log::Level::Error,
                &error.to_string(),
            )
            .unwrap();
        });
        assert!(roots.is_empty());
        let text = std::fs::read_to_string(kg_core::plugin_log_file(data.path(), &id)).unwrap();
        assert!(text.contains(&reason.to_string()), "{text}");
    }
}
