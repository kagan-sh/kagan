use std::path::Path;

#[cfg(unix)]
use std::io;

/// Creates or tightens `path` to be private to this user.
///
/// # Errors
/// When the folder cannot be created, is a link, belongs to another user, or cannot be secured.
#[cfg(unix)]
pub fn private_data_folder(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, PermissionsExt as _};

    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
        .map_err(|error| {
            io::Error::new(
                error.kind(),
                format!("cannot create {}: {error}", path.display()),
            )
        })?;
    let meta = std::fs::symlink_metadata(path).map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("cannot read {}: {error}", path.display()),
        )
    })?;
    if meta.file_type().is_symlink() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("the data folder {} is a link, not a folder", path.display()),
        ));
    }
    if !meta.is_dir() || meta.uid() != rustix::process::geteuid().as_raw() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("the data folder {} belongs to another user", path.display()),
        ));
    }
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("cannot secure {}: {error}", path.display()),
        )
    })
}

/// Creates or tightens `path` to be private to this user.
///
/// # Errors
/// When the folder cannot be created.
#[cfg(not(unix))]
pub fn private_data_folder(path: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(path).map_err(|error| {
        std::io::Error::new(
            error.kind(),
            format!("cannot create {}: {error}", path.display()),
        )
    })
}
