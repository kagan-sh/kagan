use std::ffi::OsString;
use std::path::Path;

use crate::data_folder::{data_dir_of, lock_data_dir};

fn os(value: &str) -> OsString {
    OsString::from(value)
}

#[test]
fn the_data_folder_variable_wins_over_home() {
    assert_eq!(
        data_dir_of(Some(os("/custom")), Some(os("/home/me")), None).unwrap(),
        Path::new("/custom")
    );
}

#[test]
fn home_holds_the_default_data_folder() {
    assert_eq!(
        data_dir_of(None, Some(os("/home/me")), None).unwrap(),
        Path::new("/home/me").join(".kagan")
    );
}

#[test]
fn an_empty_data_folder_variable_means_unset() {
    assert_eq!(
        data_dir_of(Some(os("")), Some(os("/home/me")), None).unwrap(),
        Path::new("/home/me").join(".kagan")
    );
}

#[test]
fn an_empty_home_falls_back_to_user_profile() {
    assert_eq!(
        data_dir_of(None, Some(os("")), Some(os("/profile"))).unwrap(),
        Path::new("/profile").join(".kagan")
    );
}

#[test]
fn no_home_or_user_profile_is_an_error() {
    assert!(data_dir_of(None, Some(os("")), None).is_err());
}

#[test]
fn a_data_folder_refuses_a_second_owner_until_the_first_lets_go() {
    let dir = tempfile::tempdir().unwrap();
    let error = {
        let _owner = lock_data_dir(dir.path()).unwrap();
        lock_data_dir(dir.path()).unwrap_err()
    };
    assert!(
        error
            .to_string()
            .contains(&format!("in use by pid {}", std::process::id())),
        "{error}"
    );
    lock_data_dir(dir.path()).unwrap();
}

#[cfg(unix)]
fn mode(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt as _;

    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

// The umask is process-wide; nextest gives each test its own process, and Drop restores it.
#[cfg(unix)]
struct Umask(libc::mode_t);

#[cfg(unix)]
impl Umask {
    fn set(mode: libc::mode_t) -> Self {
        // SAFETY: `umask` only swaps this process's file-creation mask and returns the old one.
        Self(unsafe { libc::umask(mode) })
    }
}

#[cfg(unix)]
impl Drop for Umask {
    fn drop(&mut self) {
        // SAFETY: restores the mask the constructor replaced.
        unsafe { libc::umask(self.0) };
    }
}

#[cfg(unix)]
#[test]
fn a_new_data_folder_is_private_under_any_umask() {
    for mask in [0o022, 0o000] {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let owner = {
            let _umask = Umask::set(mask);
            lock_data_dir(&data).unwrap()
        };
        assert_eq!(mode(&data), 0o700, "umask {mask:o}");
        drop(owner);
    }
}

#[cfg(unix)]
#[test]
fn an_existing_data_folder_is_tightened() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    std::fs::create_dir(&data).unwrap();
    std::fs::set_permissions(&data, std::fs::Permissions::from_mode(0o755)).unwrap();

    let _owner = lock_data_dir(&data).unwrap();

    assert_eq!(mode(&data), 0o700);
}
