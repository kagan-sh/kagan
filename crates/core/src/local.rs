use std::{
    ffi::OsStr,
    fs,
    io::{self, Read as _},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

/// What one directory entry reports about the file it names.
#[derive(Clone, Debug)]
pub struct DirEntryInfo {
    pub name: std::ffi::OsString,
    pub path: PathBuf,
    pub is_file: bool,
    pub len: u64,
    pub modified: Option<SystemTime>,
}

/// What one guarded read found.
#[derive(Debug)]
pub enum LimitedRead {
    Missing,
    Bytes(Vec<u8>),
    TooLarge,
}

/// The outcome of capturing one program without exposing its command builder.
#[must_use]
pub fn command_ok(program: &OsStr, args: &[&str], limit: Duration) -> Option<bool> {
    kg_process::capture_args(program, args, limit, || false)
        .ok()
        .map(|captured| captured.code == 0)
}

/// Lists a directory, reporting `NotFound` as an empty list.
///
/// # Errors
/// When the file system refuses the operation.
pub fn read_dir_entries(dir: &Path) -> io::Result<Vec<DirEntryInfo>> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut listed = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let meta = entry.metadata().ok();
        listed.push(DirEntryInfo {
            name: entry.file_name(),
            is_file: meta.as_ref().is_some_and(fs::Metadata::is_file),
            len: meta.as_ref().map_or(0, fs::Metadata::len),
            modified: meta.and_then(|meta| meta.modified().ok()),
            path,
        });
    }
    Ok(listed)
}

/// Reads one file, reporting a missing file as `None`.
///
/// # Errors
/// When the file system refuses the operation.
pub fn read_file(path: &Path) -> io::Result<Vec<u8>> {
    fs::read(path)
}

/// Reads a file up to `limit` bytes and reports a missing file separately.
///
/// # Errors
/// When the file system refuses the operation.
pub fn read_file_limited(path: &Path, limit: u64) -> io::Result<LimitedRead> {
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(LimitedRead::Missing),
        Err(error) => return Err(error),
    };
    let mut bytes = Vec::new();
    file.take(limit.saturating_add(1)).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Ok(LimitedRead::TooLarge);
    }
    Ok(LimitedRead::Bytes(bytes))
}

/// Reads one UTF-8 text file.
///
/// # Errors
/// When the file system refuses the operation.
pub fn read_text_file(path: &Path) -> io::Result<String> {
    fs::read_to_string(path)
}

/// Reads one file's metadata.
///
/// # Errors
/// When the file system refuses the operation.
pub fn file_meta(path: &Path) -> io::Result<fs::Metadata> {
    fs::metadata(path)
}

/// Writes one file, creating or truncating it.
///
/// # Errors
/// When the file system refuses the operation.
pub fn write_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    fs::write(path, bytes)
}

/// Creates one new file and fails when it already exists.
///
/// # Errors
/// When the file system refuses the operation.
pub fn write_new_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::io::Write as _;
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    file.write_all(bytes)
}

/// Creates a directory and its parents when missing.
///
/// # Errors
/// When the file system refuses the operation.
pub fn create_dir_all(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)
}

/// Removes one file.
///
/// # Errors
/// When the file system refuses the operation.
pub fn remove_file(path: &Path) -> io::Result<()> {
    fs::remove_file(path)
}

/// Removes one directory tree.
///
/// # Errors
/// When the file system refuses the operation.
pub fn remove_dir_all(path: &Path) -> io::Result<()> {
    fs::remove_dir_all(path)
}

/// Renames one path over another.
///
/// # Errors
/// When the file system refuses the operation.
pub fn rename_file(from: &Path, to: &Path) -> io::Result<()> {
    fs::rename(from, to)
}
