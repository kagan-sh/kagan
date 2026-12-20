use std::ffi::OsStr;

use super::{drop_gdk_scale, force_x11, gdk_allows_x11, scale_override};

#[test]
fn display_without_gdk_keeps_x11_for_the_page() {
    assert!(force_x11(Some(OsStr::new(":0")), None));
    assert!(force_x11(Some(OsStr::new(":0")), Some(OsStr::new("x11"))));
    assert!(force_x11(Some(OsStr::new(":0")), Some(OsStr::new(""))));
    assert!(force_x11(Some(OsStr::new(":0")), Some(OsStr::new("*"))));
    assert!(force_x11(
        Some(OsStr::new(":0")),
        Some(OsStr::new("wayland,x11,*"))
    ));
    assert!(force_x11(
        Some(OsStr::new(":0")),
        Some(OsStr::new("wayland,x11"))
    ));
}

#[test]
fn gdk_wayland_only_keeps_the_wayland_window() {
    assert!(!force_x11(
        Some(OsStr::new(":0")),
        Some(OsStr::new("wayland"))
    ));
    assert!(!force_x11(
        Some(OsStr::new(":0")),
        Some(OsStr::new("WAYLAND"))
    ));
    assert!(!force_x11(
        Some(OsStr::new(":0")),
        Some(OsStr::new(" wayland "))
    ));
    assert!(!force_x11(
        Some(OsStr::new(":0")),
        Some(OsStr::new(",wayland"))
    ));
    assert!(!force_x11(
        Some(OsStr::new(":0")),
        Some(OsStr::new("wayland,wayland"))
    ));
}

#[test]
fn gdk_x11_first_keeps_x11_for_the_page() {
    assert!(force_x11(
        Some(OsStr::new(":0")),
        Some(OsStr::new("x11,wayland"))
    ));
}

#[test]
fn no_display_never_forces_x11() {
    assert!(!force_x11(None, None));
    assert!(!force_x11(Some(OsStr::new("")), None));
    assert!(!force_x11(None, Some(OsStr::new("x11"))));
    assert!(!force_x11(None, Some(OsStr::new("wayland"))));
}

#[test]
fn gdk_allows_x11_only_when_x11_is_not_excluded() {
    assert!(gdk_allows_x11(None));
    assert!(gdk_allows_x11(Some(OsStr::new(""))));
    assert!(gdk_allows_x11(Some(OsStr::new("*"))));
    assert!(gdk_allows_x11(Some(OsStr::new("x11"))));
    assert!(gdk_allows_x11(Some(OsStr::new("wayland,x11,*"))));
    assert!(gdk_allows_x11(Some(OsStr::new("wayland,*,x11"))));
    assert!(!gdk_allows_x11(Some(OsStr::new("wayland"))));
    assert!(!gdk_allows_x11(Some(OsStr::new("WAYLAND"))));
    assert!(!gdk_allows_x11(Some(OsStr::new(",wayland"))));
    assert!(!gdk_allows_x11(Some(OsStr::new("wayland,xwayland"))));
}

#[test]
fn stock_omarchy_wayland_session_uses_x11_and_drops_inherited_gdk_scale() {
    let display = Some(OsStr::new(":0"));
    let gdk = Some(OsStr::new("wayland,x11,*"));
    let wayland = Some(OsStr::new("wayland-1"));
    let gdk_scale = Some(OsStr::new("2"));
    assert!(force_x11(display, gdk));
    assert!(drop_gdk_scale(true, wayland, gdk_scale, None));
}

#[test]
fn explicit_wayland_keeps_wayland_and_its_scale_environment() {
    let display = Some(OsStr::new(":0"));
    let gdk = Some(OsStr::new("wayland"));
    assert!(!force_x11(display, gdk));
    assert!(!drop_gdk_scale(
        false,
        Some(OsStr::new("wayland-1")),
        Some(OsStr::new("2")),
        None
    ));
    assert!(!drop_gdk_scale(
        false,
        Some(OsStr::new("wayland-1")),
        Some(OsStr::new("2")),
        Some(OsStr::new("1.25"))
    ));
}

#[test]
fn explicit_x11_on_wayland_drops_inherited_gdk_scale() {
    assert!(drop_gdk_scale(
        true,
        Some(OsStr::new("wayland-1")),
        Some(OsStr::new("2")),
        None
    ));
}

#[test]
fn plain_x11_keeps_user_gdk_scale() {
    assert!(!drop_gdk_scale(true, None, Some(OsStr::new("2")), None));
    assert!(!drop_gdk_scale(
        true,
        Some(OsStr::new("")),
        Some(OsStr::new("2")),
        None
    ));
}

#[test]
fn gdk_scale_one_is_kept_under_xwayland() {
    assert!(!drop_gdk_scale(
        true,
        Some(OsStr::new("wayland-1")),
        Some(OsStr::new("1")),
        None
    ));
    assert!(!drop_gdk_scale(
        true,
        Some(OsStr::new("wayland-1")),
        Some(OsStr::new(" 1 ")),
        None
    ));
}

#[test]
fn kg_scale_override_replaces_gdk_scale_on_x11() {
    assert!(drop_gdk_scale(
        true,
        None,
        Some(OsStr::new("2")),
        Some(OsStr::new("1.25"))
    ));
    assert!(drop_gdk_scale(
        true,
        None,
        Some(OsStr::new("2")),
        Some(OsStr::new("2"))
    ));
    assert!(!drop_gdk_scale(true, None, None, Some(OsStr::new("1.25"))));
    assert!(!drop_gdk_scale(
        true,
        None,
        Some(OsStr::new("2")),
        Some(OsStr::new("auto"))
    ));
    assert!(drop_gdk_scale(
        true,
        Some(OsStr::new("wayland-1")),
        Some(OsStr::new("2")),
        Some(OsStr::new("auto"))
    ));
}

#[test]
fn scale_override_accepts_only_positive_numbers() {
    assert_eq!(scale_override(Some(OsStr::new("1.25"))), Some("1.25"));
    assert_eq!(scale_override(Some(OsStr::new(" 2 "))), Some("2"));
    assert_eq!(scale_override(Some(OsStr::new(""))), None);
    assert_eq!(scale_override(Some(OsStr::new("0"))), None);
    assert_eq!(scale_override(Some(OsStr::new("-1"))), None);
    assert_eq!(scale_override(Some(OsStr::new("nan"))), None);
    assert_eq!(scale_override(Some(OsStr::new("inf"))), None);
    assert_eq!(scale_override(Some(OsStr::new("auto"))), None);
    assert_eq!(scale_override(None), None);
}

#[cfg(unix)]
#[test]
fn a_linked_data_folder_is_refused() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("real");
    std::fs::create_dir(&real).unwrap();
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let error = kg_core::private_data_folder(&link).unwrap_err();
    assert!(
        error.to_string().contains("is a link, not a folder"),
        "{error}"
    );
    assert!(
        error.to_string().starts_with("the folder ") && !error.to_string().contains("data folder"),
        "the error names the folder that failed, not the data folder: {error}"
    );
    assert!(!real.join("kagan.lock").exists());

    let owned = dir.path().join("owned");
    std::fs::create_dir(&owned).unwrap();
    std::fs::set_permissions(&owned, std::fs::Permissions::from_mode(0o755)).unwrap();
    kg_core::private_data_folder(&owned).unwrap();
    assert_eq!(
        std::fs::symlink_metadata(&owned)
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
}

#[cfg(unix)]
#[test]
fn sigterm_delivers_quit_notification_via_self_pipe() {
    let (sender, receiver) = async_channel::bounded(1);
    crate::signal::install(move || {
        let _ = sender.try_send(());
    })
    .unwrap();
    // SAFETY: `SIGTERM` is handled by the handler installed above in this isolated test process.
    assert_eq!(unsafe { libc::raise(libc::SIGTERM) }, 0);
    receiver
        .recv_blocking()
        .expect("signal handler notified receiver");
}
