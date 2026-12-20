use super::{status_label, update_subtitle, update_title};

#[test]
fn the_update_card_names_the_offered_version_and_its_state() {
    assert_eq!(update_title("99.0.0", false), "kagan 99.0.0 is available");
    assert_eq!(
        update_title("99.0.0", true),
        "kagan 99.0.0 is ready to install"
    );
    assert_eq!(status_label(false), "Update available");
    assert_eq!(status_label(true), "Update ready");
}

#[test]
fn the_subtitle_names_both_versions_and_signed_notes() {
    assert_eq!(
        update_subtitle("0.28.0", "99.0.0", true),
        "v0.28.0 → v99.0.0 · Signed release notes"
    );
    assert_eq!(
        update_subtitle("0.28.0", "99.0.0", false),
        "v0.28.0 → v99.0.0"
    );
}
