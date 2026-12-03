use super::*;
use kg_domain::{Timestamp, ToolCall, ToolKind, ToolStatus};

fn tool(name: Option<&str>, kind: ToolKind, title: &str, input: serde_json::Value) -> ToolRow {
    ToolRow {
        call: ToolCall {
            id: "t1".into(),
            name: name.map(str::to_owned),
            kind: Some(kind),
            title: Some(title.into()),
            status: Some(ToolStatus::Completed),
            input: Some(input),
            output: None,
            diff: Vec::new(),
            locations: Vec::new(),
            approval: None,
        },
        counts: (0, 0),
        from: Timestamp(0),
        to: Timestamp(1000),
    }
}

#[test]
fn an_mcp_name_reads_as_its_server_and_tool() {
    assert_eq!(
        of(&tool(
            Some("mcp__github__create_issue"),
            ToolKind::Other,
            "Create issue",
            serde_json::json!({}),
        )
        .call),
        WorkKind::Mcp {
            server: "github".into(),
            tool: "create_issue".into(),
        }
    );
}

#[test]
fn kagans_own_server_is_recognised_by_its_name() {
    assert_eq!(
        of(&tool(
            Some("kagan_open_pull_request"),
            ToolKind::Other,
            "Open PR",
            serde_json::json!({}),
        )
        .call),
        WorkKind::Mcp {
            server: "kagan".into(),
            tool: "open_pull_request".into(),
        }
    );
}

#[test]
fn a_skill_load_is_named_by_its_input() {
    let kind = of(&tool(
        Some("skill_load"),
        ToolKind::Other,
        "Load a skill",
        serde_json::json!({"name": "rust-review"}),
    )
    .call);
    assert_eq!(
        kind,
        WorkKind::Skill {
            name: "rust-review".into()
        }
    );
    let title_only = of(&tool(
        None,
        ToolKind::Other,
        "load skill playwright-debugging",
        serde_json::json!({"name": "playwright-debugging"}),
    )
    .call);
    assert_eq!(
        title_only,
        WorkKind::Skill {
            name: "playwright-debugging".into()
        }
    );
}

#[test]
fn an_unknown_agent_tool_keeps_its_kind_and_title() {
    let kind = of(&tool(
        Some("some_agent_tool"),
        ToolKind::Read,
        "Read file",
        serde_json::json!({"path": "a.ts"}),
    )
    .call);
    assert_eq!(kind, WorkKind::Read);
    assert_eq!(
        title(
            &kind,
            &tool(
                Some("some_agent_tool"),
                ToolKind::Read,
                "Read file",
                serde_json::json!({"path": "a.ts"}),
            )
            .call
        ),
        Some("a.ts".into())
    );
}

#[test]
fn an_unrecognised_call_is_named_by_the_agents_own_tool() {
    let call = tool(
        Some("execute"),
        ToolKind::Other,
        "execute",
        serde_json::json!({}),
    )
    .call;
    assert_eq!(
        label(&WorkKind::Other, &call, ToolStage::Settled),
        "Used execute",
        "a call kagan does not know still names its tool"
    );
    assert_eq!(
        title(&WorkKind::Other, &call),
        None,
        "the title does not repeat the name the label now says"
    );
}

#[test]
fn a_tool_name_a_row_cannot_hold_is_cut() {
    let long = "a_name_that_goes_on_and_on_and_on";
    let call = tool(Some(long), ToolKind::Other, "x", serde_json::json!({})).call;
    assert_eq!(
        label(&WorkKind::Other, &call, ToolStage::Settled),
        "Used a_name_that_goes_on_and_on_…",
        "the label keeps to its width, so the row's right end still fits"
    );
    assert_eq!(
        badge(&WorkKind::Mcp {
            server: long.into(),
            tool: "read".into(),
        })
        .as_deref(),
        Some("a_name_that_g…"),
        "the badge is a chip, and it keeps to its own width too"
    );
}

#[test]
fn a_cut_name_is_still_whole_in_the_rows_name_slot() {
    let long = "a_name_that_goes_on_and_on_and_on";
    let mcp = WorkKind::Mcp {
        server: "a_very_long_server".into(),
        tool: "a_very_long_tool".into(),
    };
    let call = tool(None, ToolKind::Other, "x", serde_json::json!({})).call;
    assert_eq!(
        name(&mcp, &call).as_deref(),
        Some("a_very_long_server.a_very_long_tool"),
        "the tooltip holds the whole MCP name the label cut"
    );
    let other = tool(Some(long), ToolKind::Other, "x", serde_json::json!({})).call;
    assert_eq!(
        name(&WorkKind::Other, &other).as_deref(),
        Some(long),
        "the tooltip holds the whole tool name the label cut"
    );
    assert_eq!(
        name(&WorkKind::Read, &other),
        None,
        "a title is its own name"
    );
}

#[test]
fn a_commands_title_is_one_line() {
    let row = tool(
        None,
        ToolKind::Execute,
        "Ran command",
        serde_json::json!({"command": "cat <<'PY'\none\ntwo\nPY"}),
    );
    assert_eq!(
        title(&WorkKind::Execute, &row.call).as_deref(),
        Some("cat <<'PY' one two PY"),
        "a heredoc's newlines would draw over the rows around it"
    );
}

#[test]
fn a_fenced_read_counts_the_lines_its_block_shows() {
    let mut row = tool(
        None,
        ToolKind::Read,
        "Read file",
        serde_json::json!({"file_path": "a.ts"}),
    );
    row.call.output = Some("```console\none\ntwo\nthree\n```".into());
    assert_eq!(
        meta(&WorkKind::Read, &row).as_deref(),
        Some("1 s · 3 lines"),
        "the block draws three lines, so the row counts three"
    );
}

#[test]
fn a_row_shows_a_span_only_once_it_has_run() {
    let mut row = tool(None, ToolKind::Execute, "cargo t", serde_json::json!({}));
    row.call.status = Some(ToolStatus::Pending);
    assert_eq!(meta(&WorkKind::Execute, &row), None);
    row.call.status = Some(ToolStatus::InProgress);
    assert_eq!(meta(&WorkKind::Execute, &row).as_deref(), Some("1 s"));
}

#[test]
fn a_title_is_cut_at_a_word() {
    assert_eq!(cut("one two three", 60), "one two three");
    assert_eq!(cut("one two three four", 9), "one two…");
    assert_eq!(
        cut("a_single_long_token_here", 10),
        "a_single_…",
        "a token with no space is cut anyway, and says so"
    );
}

#[test]
fn a_span_reads_in_seconds_then_minutes() {
    assert_eq!(span_text(Duration::from_millis(300)), "1 s");
    assert_eq!(span_text(Duration::from_secs(18)), "18 s");
    assert_eq!(span_text(Duration::from_secs(72)), "1 min 12 s");
}

#[test]
fn a_fenced_output_still_names_its_exit() {
    let mut row = tool(
        None,
        ToolKind::Execute,
        "Ran command",
        serde_json::json!({"command": "ls"}),
    );
    row.call.output = Some("```console\none\nexit code 0\n```".into());
    assert_eq!(meta(&WorkKind::Execute, &row), Some("1 s · exit 0".into()));
}

#[test]
fn a_fence_goes_and_a_line_that_only_looks_like_one_stays() {
    assert_eq!(unfenced("```console\none\ntwo\n```"), "one\ntwo");
    assert_eq!(unfenced("one\n```\ntwo"), "one\n```\ntwo");
    assert_eq!(unfenced("```\nunclosed"), "unclosed");
    assert_eq!(unfenced("plain"), "plain");
    assert_eq!(
        unfenced("```console\r\none\r\ntwo\r\n```").lines().next(),
        Some("one"),
        "a fence written with CRLF leaves no blank first line"
    );
    assert_eq!(
        unfenced("```console\n```"),
        "",
        "an empty fenced block holds no fence line"
    );
}
