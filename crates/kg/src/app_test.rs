use std::ffi::OsStr;

use super::{force_x11, gdk_names_wayland};

#[test]
fn display_without_gdk_keeps_x11_for_the_page() {
    assert!(force_x11(Some(OsStr::new(":0")), None));
    assert!(force_x11(Some(OsStr::new(":0")), Some(OsStr::new("x11"))));
    assert!(force_x11(Some(OsStr::new(":0")), Some(OsStr::new(""))));
    assert!(force_x11(Some(OsStr::new(":0")), Some(OsStr::new("*"))));
}

#[test]
fn gdk_wayland_first_keeps_the_wayland_window() {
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
        Some(OsStr::new("wayland,x11"))
    ));
    assert!(!force_x11(
        Some(OsStr::new(":0")),
        Some(OsStr::new(",wayland"))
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
fn gdk_wayland_names_only_wayland_first() {
    assert!(gdk_names_wayland(Some(OsStr::new("wayland"))));
    assert!(gdk_names_wayland(Some(OsStr::new(",wayland"))));
    assert!(!gdk_names_wayland(None));
    assert!(!gdk_names_wayland(Some(OsStr::new(""))));
    assert!(!gdk_names_wayland(Some(OsStr::new("x11"))));
    assert!(!gdk_names_wayland(Some(OsStr::new("x11,wayland"))));
    assert!(!gdk_names_wayland(Some(OsStr::new("*"))));
}

#[test]
fn catalog_includes_gpui_component_and_kagan() {
    let catalog = super::component_catalog().unwrap();
    let names: Vec<_> = catalog
        .descriptors()
        .map(gpui_shell::ComponentDescriptor::name)
        .collect();
    for name in ["Spinner", "ThreadTitle", "ThreadStatus", "Markdown"] {
        assert!(names.contains(&name), "{name} missing from {names:?}");
    }
    assert!(catalog.initializer().is_some());
    assert!(catalog.window_opener().is_some());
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
    let error = super::private_data_folder(&link).unwrap_err();
    assert!(
        error.to_string().contains("is a link, not a folder"),
        "{error}"
    );
    assert!(!real.join("kagan.lock").exists());

    let owned = dir.path().join("owned");
    std::fs::create_dir(&owned).unwrap();
    std::fs::set_permissions(&owned, std::fs::Permissions::from_mode(0o755)).unwrap();
    super::private_data_folder(&owned).unwrap();
    assert_eq!(
        std::fs::symlink_metadata(&owned)
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
}
