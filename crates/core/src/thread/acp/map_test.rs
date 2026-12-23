use super::super::wire::{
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
    let options = session_options(Some(modes.clone()), Vec::new());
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
    let options = session_options(Some(modes.clone()), config_options(vec![config]));
    let ids: Vec<&str> = options.iter().map(|option| option.id.as_str()).collect();
    assert_eq!(ids, ["mode", "model"], "{options:?}");
    assert_eq!(options[1].category.as_deref(), Some("model"));

    let mode = SessionConfigOption::select(
        "mode",
        "Mode",
        "yolo",
        vec![SessionConfigSelectOption::new("yolo", "YOLO")],
    );
    let options = session_options(Some(modes), config_options(vec![mode]));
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
    assert!(config_options(vec![fast]).is_empty(), "no values to name");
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
    let kept = input(big);
    let serde_json::Value::String(text) = &kept else {
        panic!("a marker: {kept:?}");
    };
    assert!(text.ends_with(CUT), "{}", &text[text.len() - 40..]);
    assert!(text.len() <= TOOL_INPUT_MAX + CUT.len());
    assert_eq!(
        input(serde_json::json!({"path": "a.ts"})),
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

fn permission_call(input: Option<serde_json::Value>, title: Option<&str>) -> ToolCall {
    ToolCall {
        id: "call_1".into(),
        name: Some("bash".into()),
        kind: Some(ToolKind::Execute),
        title: title.map(str::to_owned),
        status: Some(ToolStatus::Pending),
        input,
        output: None,
        diff: Vec::new(),
        locations: vec![ToolLocation {
            path: "/work/kagan".into(),
            line: None,
        }],
        approval: None,
    }
}

#[test]
fn a_permission_names_the_command_line_it_asks_for() {
    let call = permission_call(
        Some(serde_json::json!({"CommandLine": "cargo t -p kg-core"})),
        Some("Run the tests"),
    );
    let detail = detail(&call).expect("a command");
    assert_eq!(
        detail.command.as_deref(),
        Some("cargo t -p kg-core"),
        "{detail:?}"
    );
    assert_eq!(detail.path.as_deref(), Some("/work/kagan"), "{detail:?}");
}

#[test]
fn a_permission_without_a_command_line_falls_back_to_its_title() {
    let call = permission_call(None, Some("Run the tests"));
    let shown = detail(&call).expect("a title");
    assert_eq!(shown.command.as_deref(), Some("Run the tests"), "{shown:?}");
    let bare = ToolCall {
        input: None,
        title: None,
        locations: Vec::new(),
        ..permission_call(None, None)
    };
    assert!(detail(&bare).is_none(), "nothing to show is no detail");
}

#[test]
fn a_permission_cuts_a_command_that_runs_on() {
    let long = "x".repeat(DETAIL_TEXT_MAX + 1);
    let call = permission_call(Some(serde_json::json!({"command": long})), None);
    let command = detail(&call).expect("a command").command.expect("cut");
    assert!(
        command.len() < DETAIL_TEXT_MAX + CUT.len() + 4,
        "{}",
        command.len()
    );
    assert!(command.ends_with(CUT), "{}", &command[command.len() - 40..]);
}

#[test]
fn a_permission_names_the_file_search_or_page_it_asks_for() {
    for (input, want) in [
        (serde_json::json!({"file_path": "src/lib.rs"}), "src/lib.rs"),
        (serde_json::json!({"path": "src/lib.rs"}), "src/lib.rs"),
        (serde_json::json!({"pattern": "TODO"}), "TODO"),
        (serde_json::json!({"query": "TODO"}), "TODO"),
        (serde_json::json!({"glob": "*.rs"}), "*.rs"),
        (
            serde_json::json!({"url": "https://example.com"}),
            "https://example.com",
        ),
    ] {
        let call = permission_call(Some(input), None);
        assert_eq!(
            detail(&call).expect("a target").command.as_deref(),
            Some(want),
            "the card names the tool target"
        );
    }
}

#[test]
fn a_permission_without_a_named_target_falls_back_to_its_diff_path() {
    let call = ToolCall {
        kind: Some(ToolKind::Edit),
        input: None,
        diff: vec![ToolDiff {
            path: "src/lib.rs".into(),
            old: None,
            new: "+ one".into(),
        }],
        ..permission_call(None, None)
    };
    assert_eq!(
        detail(&call).expect("a target").command.as_deref(),
        Some("src/lib.rs")
    );
}

#[test]
fn a_whitespace_command_falls_back_to_the_title_and_a_long_title_is_cut() {
    let call = permission_call(
        Some(serde_json::json!({"command": "   "})),
        Some("Run the tests"),
    );
    assert_eq!(
        detail(&call).expect("a title").command.as_deref(),
        Some("Run the tests")
    );
    let long = "x".repeat(DETAIL_TEXT_MAX + 1);
    let call = permission_call(None, Some(&long));
    let command = detail(&call).expect("a title").command.expect("cut");
    assert!(
        command.len() < DETAIL_TEXT_MAX + CUT.len() + 4,
        "{}",
        command.len()
    );
    assert!(command.ends_with(CUT), "{}", &command[command.len() - 40..]);
}

#[test]
fn an_empty_location_path_never_draws_an_empty_row() {
    let call = ToolCall {
        locations: vec![ToolLocation {
            path: "   ".into(),
            line: None,
        }],
        ..permission_call(Some(serde_json::json!({"command": "cargo t"})), None)
    };
    let shown = detail(&call).expect("a command");
    assert_eq!(shown.command.as_deref(), Some("cargo t"), "{shown:?}");
    assert!(shown.path.is_none(), "no path row: {shown:?}");
}
