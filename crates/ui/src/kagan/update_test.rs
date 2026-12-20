use super::{
    AT_QUIT, COPY_BREW, FULL_NOTES, FULL_NOTES_LINK, GOT_IT, NOT_NOW, RESTART, status_label,
    update_subtitle, update_title,
};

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

#[test]
fn the_editorial_controls_keep_their_words() {
    assert_eq!(NOT_NOW, "Not now");
    assert_eq!(AT_QUIT, "At quit");
    assert_eq!(RESTART, "Restart & install");
    assert_eq!(COPY_BREW, "Copy brew command");
    assert_eq!(FULL_NOTES, "Full release notes");
    assert_eq!(FULL_NOTES_LINK, "Full release notes ↗");
    assert_eq!(GOT_IT, "Got it");
}
