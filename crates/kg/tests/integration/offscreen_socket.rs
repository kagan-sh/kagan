#![cfg(unix)]
use std::os::unix::net::UnixListener;

use crate::helpers::{kg_bin, private_dir};

#[test]
fn offscreen_refuses_a_socket_another_app_listens_on() {
    let dir = tempfile::tempdir().unwrap();
    // A named socket only opens in a folder no other user can enter.
    private_dir(dir.path());
    let socket = dir.path().join("kg.sock");
    let _other_app = UnixListener::bind(&socket).unwrap();

    let output = kg_bin()
        .arg("--offscreen")
        .env("KG_SOCKET", &socket)
        .env("KG_DATA_DIR", dir.path().join("data"))
        .output()
        .unwrap();

    assert!(!output.status.success(), "an app is already there");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("already listening"), "{stderr}");
}
