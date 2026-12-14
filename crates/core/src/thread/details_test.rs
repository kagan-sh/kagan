use super::*;

#[test]
fn a_flag_like_name_is_no_range() {
    assert_eq!(safe_range("main"), Some("main...HEAD".into()));
    assert!(safe_range("-main").is_none());
    assert!(safe_range("--all").is_none());
}
