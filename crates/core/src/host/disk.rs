//! How much room a folder's file system has left.

use std::path::Path;

/// The bytes `path`'s file system can still take, or `None` where the system cannot say.
pub(crate) fn free_bytes(path: &Path) -> Option<u64> {
    platform(path)
}

pub(crate) fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    let mut temp = path.as_os_str().to_os_string();
    temp.push(".tmp");
    let temp = std::path::PathBuf::from(temp);
    let written = std::fs::write(&temp, text).and_then(|()| std::fs::rename(&temp, path));
    if written.is_err() {
        _ = std::fs::remove_file(&temp);
    }
    written
}

#[cfg(unix)]
fn platform(path: &Path) -> Option<u64> {
    let stats = rustix::fs::statvfs(path).ok()?;
    Some(stats.f_bavail.saturating_mul(stats.f_frsize))
}

#[cfg(windows)]
fn platform(path: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt as _;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut free = 0_u64;
    // SAFETY: `wide` is NUL-terminated and `free` is a live out-parameter; the two totals Windows
    // also writes are optional and passed as null.
    let called = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &raw mut free,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    (called != 0).then_some(free)
}

#[cfg(not(any(unix, windows)))]
fn platform(_: &Path) -> Option<u64> {
    None
}
