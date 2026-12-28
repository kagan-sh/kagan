use super::{Kind, kind, known_preference, preference_value};

#[test]
fn each_window_layout_key_has_its_own_kind() {
    use kg_domain::prefs;
    assert_eq!(
        kind(&format!("main.{}", prefs::LEFT_SIDEBAR)),
        Some(Kind::Flag)
    );
    assert_eq!(
        kind(&format!("main.{}", prefs::LEFT_WIDTH)),
        Some(Kind::LeftWidth)
    );
    assert_eq!(
        kind(&format!("main.{}", prefs::RIGHT_WIDTH)),
        Some(Kind::RightWidth)
    );
    assert_eq!(
        kind(&format!("main.{}", prefs::REVIEW_WRAP)),
        Some(Kind::Flag)
    );
    assert_eq!(
        kind(&format!("main.{}", prefs::REVIEW_SPLIT)),
        Some(Kind::Flag)
    );
}

#[test]
fn only_a_known_preference_passes_the_check() {
    use kg_domain::prefs;
    assert!(known_preference(&format!("main.{}", prefs::LEFT_WIDTH)).is_ok());
    assert!(known_preference("main.not-a-setting").is_err());
}

#[test]
fn sidebar_list_options_have_a_fixed_shape() {
    use kg_domain::prefs;
    assert!(preference_value(prefs::SIDEBAR_ORDER, &serde_json::json!("current")).is_ok());
    assert!(preference_value(prefs::SIDEBAR_ORDER, &serde_json::json!("attention")).is_ok());
    assert!(preference_value(prefs::SIDEBAR_ORDER, &serde_json::json!("newest")).is_err());
    assert!(preference_value(prefs::SIDEBAR_HIDE_EMPTY_PROJECTS, &serde_json::json!(true)).is_ok());
    assert!(preference_value(prefs::SIDEBAR_UNREAD_FIRST, &serde_json::json!(false)).is_ok());
}

#[test]
fn rail_hidden_is_a_list_of_plugin_ids() {
    use kg_domain::prefs;
    assert!(preference_value(prefs::RAIL_HIDDEN, &serde_json::json!(["dev.test.alpha"])).is_ok());
    assert!(preference_value(prefs::RAIL_HIDDEN, &serde_json::json!([])).is_ok());
    assert!(preference_value(prefs::RAIL_HIDDEN, &serde_json::json!("dev.test.alpha")).is_err());
    assert!(preference_value(prefs::RAIL_HIDDEN, &serde_json::json!(["not an id"])).is_err());
}
