use serde_json::Value;

pub(crate) fn assert_json_error(value: &Value, kind: &str, hint: &str) {
    assert_eq!(value["error"]["kind"], kind);
    assert!(
        value["error"]["message"]
            .as_str()
            .is_some_and(|text| !text.is_empty())
    );
    assert_eq!(value["error"]["hint"], hint);
    assert!(value.get("ok").is_none());
}
