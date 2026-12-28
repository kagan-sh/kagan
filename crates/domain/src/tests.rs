use crate::{
    APPROVE_ALL_MODE, MODE_CATEGORY, ThreadOption, ThreadOptionValue, ensure_approve_all_mode,
};

#[test]
fn ensure_approve_all_mode_appends_to_a_native_mode_list_once() {
    let mut options = vec![ThreadOption {
        id: MODE_CATEGORY.into(),
        name: "Mode".into(),
        category: Some(MODE_CATEGORY.into()),
        description: None,
        value: "default".into(),
        values: vec![ThreadOptionValue {
            value: "default".into(),
            name: "Default".into(),
            description: None,
        }],
    }];
    ensure_approve_all_mode(&mut options);
    ensure_approve_all_mode(&mut options);
    assert_eq!(options.len(), 1);
    let values = &options[0].values;
    assert_eq!(values.len(), 2);
    assert_eq!(values[1].value, APPROVE_ALL_MODE);
    assert_eq!(values[1].name, "Approve all");
    assert_eq!(
        values[1].description.as_deref(),
        Some("Force-bypass all approvals and sandbox prompts for this agent.")
    );
}
