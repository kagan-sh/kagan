use std::ffi::OsString;
use std::path::{Path, PathBuf};

use serde_json::json;

use super::setting_holds;

#[cfg(unix)]
fn non_utf8_path() -> PathBuf {
    use std::os::unix::ffi::OsStringExt as _;
    PathBuf::from(OsString::from_vec(b"notes-\xff".to_vec()))
}

#[cfg(windows)]
fn non_utf8_path() -> PathBuf {
    use std::os::windows::ffi::OsStringExt as _;
    PathBuf::from(OsString::from_wide(&[0x6e, 0xd800]))
}

#[test]
fn a_non_utf8_path_is_refused_when_the_setting_is_absent() {
    let path = non_utf8_path();
    assert!(path.to_str().is_none());
    assert!(!setting_holds(None, &path));
    assert!(!setting_holds(Some(&json!("notes")), &path));
}

#[test]
fn a_setting_holds_only_its_own_path() {
    let path = Path::new("/tmp/notes");
    assert!(setting_holds(Some(&json!("/tmp/notes")), path));
    assert!(!setting_holds(Some(&json!("/tmp/other")), path));
    assert!(!setting_holds(None, path));
}
