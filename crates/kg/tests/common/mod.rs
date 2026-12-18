use serde_json::Value;

pub(crate) fn assert_json_error(value: &Value, kind: &str, hint: Option<&str>) {
    assert_eq!(value["error"]["kind"], kind);
    assert!(
        value["error"]["message"]
            .as_str()
            .is_some_and(|text| !text.is_empty())
    );
    match hint {
        Some(hint) => assert_eq!(value["error"]["hint"], hint),
        None => assert!(value["error"].get("hint").is_none(), "{value}"),
    }
    assert!(value.get("ok").is_none());
}
