use kg_domain::MODE_CATEGORY;

use super::*;

fn two(option_id: &str, name: &str, current: &str, values: &[(&str, &str)]) -> ThreadOption {
    ThreadOption {
        id: option_id.into(),
        name: name.into(),
        category: None,
        description: None,
        value: current.into(),
        values: values
            .iter()
            .map(|(value, name)| ThreadOptionValue {
                value: (*value).into(),
                name: (*name).into(),
                description: Some(format!("{name} does its own thing")),
            })
            .collect(),
    }
}

fn a_mode(current: &str, values: &[(&str, &str)]) -> ThreadOption {
    ThreadOption {
        category: Some(MODE_CATEGORY.into()),
        ..two("mode", "Mode", current, values)
    }
}

#[test]
fn a_switch_sends_the_other_end_and_asks_before_a_risky_mode_is_turned_on() {
    let fast = two(
        "fast_mode",
        "Fast mode",
        "off",
        &[("off", "Off"), ("on", "On")],
    );
    let ends = switch(&fast).expect("two ends");
    assert!(
        matches!(clicked(&fast, false, &ends), Click::Send(value) if value.value == "on"),
        "off sends on"
    );
    assert!(
        matches!(clicked(&fast, true, &ends), Click::Send(value) if value.value == "off"),
        "on sends off"
    );

    let risky = a_mode("off", &[("off", "Off"), ("on", "Bypass permissions")]);
    let ends = switch(&risky).expect("two ends");
    assert!(
        matches!(clicked(&risky, false, &ends), Click::Confirm(value) if value.value == "on"),
        "turning a risky mode on asks first"
    );
    assert!(
        matches!(clicked(&risky, true, &ends), Click::Send(value) if value.value == "off"),
        "turning it off asks nothing"
    );
}

#[test]
fn a_switch_names_its_group_and_value_and_keeps_the_description_in_its_tooltip() {
    let mode = a_mode("default", &[("default", "Manual"), ("plan", "Plan")]);
    let current = mode.current().expect("a value in force");
    let (label, tooltip) = switch_text(&mode, current, false);
    assert_eq!(label, "Mode: Manual");
    assert_eq!(
        tooltip, "Mode: Manual. Manual does its own thing. Turn it on.",
        "the value's own description and the click's hint ride in the tooltip"
    );
}
