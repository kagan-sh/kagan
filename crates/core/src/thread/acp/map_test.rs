use agent_client_protocol::v1::schema::{
    Diff, SessionConfigBoolean, SessionConfigOptionCategory, SessionConfigSelectOption, SessionMode,
};

use super::*;

#[test]
fn an_answers_modes_and_options_become_one_list() {
    let modes = SessionModeState::new(
        "default",
        vec![
            SessionMode::new("default", "Manual"),
            SessionMode::new("yolo", "YOLO").description("Runs anything"),
        ],
    );
    let options = session_options(Some(&modes), Vec::new());
    assert_eq!(options.len(), 1, "{options:?}");
    assert!(options[0].is_mode());
    assert_eq!(options[0].id, MODE_CATEGORY);
    assert_eq!(options[0].value, "default");
    assert_eq!(
        options[0].values[1].description.as_deref(),
        Some("Runs anything")
    );

    let mut config = SessionConfigOption::select(
        "model",
        "Model",
        "opus",
        vec![SessionConfigSelectOption::new("opus", "Opus 5.5")],
    );
    config.category = Some(SessionConfigOptionCategory::Model);
    let options = session_options(Some(&modes), config_options(&[config]));
    let ids: Vec<&str> = options.iter().map(|option| option.id.as_str()).collect();
    assert_eq!(ids, ["mode", "model"], "{options:?}");
    assert_eq!(options[1].category.as_deref(), Some("model"));

    let mode = SessionConfigOption::select(
        "mode",
        "Mode",
        "yolo",
        vec![SessionConfigSelectOption::new("yolo", "YOLO")],
    );
    let options = session_options(Some(&modes), config_options(&[mode]));
    assert_eq!(
        options.len(),
        1,
        "the option named mode replaces the modes entry: {options:?}"
    );
    assert_eq!(options[0].value, "yolo");
}

#[test]
fn a_boolean_option_is_left_to_a_later_slice() {
    let fast = SessionConfigOption::new(
        "fast",
        "Fast mode",
        SessionConfigKind::Boolean(SessionConfigBoolean::new(true)),
    );
    assert!(config_options(&[fast]).is_empty(), "no values to name");
}

#[test]
fn an_output_that_names_its_text_once_keeps_one_copy() {
    let content = vec![ToolCallContent::Content(Content::new(ContentBlock::Text(
        TextContent::new("line one\nline two"),
    )))];
    let raw = serde_json::json!("line one\nline two");
    assert_eq!(
        output(&content, Some(&raw)),
        Some("line one\nline two".to_owned())
    );
    assert_eq!(
        output(&[], Some(&raw)),
        Some("line one\nline two".to_owned())
    );
}

#[test]
fn many_text_blocks_are_capped_together() {
    let content: Vec<ToolCallContent> = (0..4)
        .map(|_| {
            ToolCallContent::Content(Content::new(ContentBlock::Text(TextContent::new(
                "é".repeat(TOOL_TEXT_MAX / 2),
            ))))
        })
        .collect();
    let joined = output(&content, None).expect("an output");
    assert!(
        joined.len() < TOOL_TEXT_MAX + CUT.len() + 4,
        "{}",
        joined.len()
    );
    assert!(joined.ends_with(CUT));
}

#[test]
fn an_input_too_large_to_carry_reads_as_a_marker() {
    let big = serde_json::json!({"file_path": "a.ts", "content": "x".repeat(TOOL_INPUT_MAX)});
    let kept = input(&big);
    let serde_json::Value::String(text) = &kept else {
        panic!("a marker: {kept:?}");
    };
    assert!(text.ends_with(CUT), "{}", &text[text.len() - 40..]);
    assert!(text.len() <= TOOL_INPUT_MAX + CUT.len());
    assert_eq!(
        input(&serde_json::json!({"path": "a.ts"})),
        serde_json::json!({"path": "a.ts"})
    );
}

#[test]
fn a_long_output_is_cut_at_a_character() {
    let long = "é".repeat(TOOL_TEXT_MAX);
    let cut = cap(long);
    assert!(cut.len() < TOOL_TEXT_MAX + CUT.len() + 4, "{}", cut.len());
    assert!(cut.ends_with(CUT), "{}", &cut[cut.len() - 40..]);
    assert_eq!(cap("short".into()), "short");
}

#[test]
fn a_diff_too_long_is_cut_at_a_character_on_both_sides() {
    let long = "é".repeat(TOOL_TEXT_MAX);
    let changed = format!("{long}x");
    let content = vec![ToolCallContent::Diff(
        Diff::new("a.ts", changed).old_text(long),
    )];
    let diff = diffs(&content).remove(0);
    let old = diff.old.expect("an old side");
    assert!(old.len() < TOOL_TEXT_MAX + CUT.len() + 4, "{}", old.len());
    assert!(old.ends_with(CUT), "{}", &old[old.len() - 40..]);
    assert!(diff.new.len() < TOOL_TEXT_MAX + CUT.len() + 4);
    assert!(
        diff.new.ends_with(CUT),
        "{}",
        &diff.new[diff.new.len() - 40..]
    );
}

#[test]
fn a_one_line_edit_keeps_only_its_context() {
    let lines: Vec<String> = (0..8000).map(|n| format!("line {n}")).collect();
    let mut changed = lines.clone();
    changed[4000] = "line 4000 edited".into();
    let old = lines.join("\n");
    let new = changed.join("\n");
    assert!(old.len() > 70 * 1024, "{}", old.len());
    let (old, new) = trim(Some(old.as_str()), &new);
    let old = old.expect("an old side");
    assert!(
        old.len() + new.len() < 2 * 1024,
        "{}/{}",
        old.len(),
        new.len()
    );
    assert!(old.contains("line 4000"), "{old}");
    assert!(new.contains("line 4000 edited"), "{new}");
    assert!(
        new.contains("line 3997") && new.contains("line 4003"),
        "{new}"
    );
    assert!(!new.contains("line 0\nline 1\n"), "{new}");
    assert!(!new.contains("line 7999"), "{new}");
}

#[test]
fn a_small_diff_and_a_new_file_pass_through() {
    let (old, new) = trim(Some("a\nb"), "a\nc");
    assert_eq!(old.as_deref(), Some("a\nb"));
    assert_eq!(new, "a\nc");
    let (old, new) = trim(None, "whole");
    assert!(old.is_none());
    assert_eq!(new, "whole");
    let (old, new) = trim(Some("same"), "same");
    assert_eq!(old.as_deref(), Some("same"));
    assert_eq!(new, "same");
}

#[test]
fn an_identical_large_diff_collapses_instead_of_persisting_twice() {
    let big = "line\n".repeat(20_000);
    let (old, new) = trim(Some(big.as_str()), &big);
    assert_eq!(old.as_deref(), Some(""));
    assert_eq!(new, "");
}
