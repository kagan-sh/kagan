use super::map::*;
use super::wire;
use kg_domain::{NoticeSeverity, ToolKind, ToolStatus, TurnOutcome};

fn event(line: &str) -> wire::Record {
    wire::parse(line).expect("a record")
}

#[test]
fn deltas_map_to_text_and_thought_and_other_updates_are_ignored() {
    let text = event(
        r#"{"type":"message_update","assistantMessageEvent":{"type":"text_delta","contentIndex":0,"delta":"Hi"}}"#,
    );
    let wire::Record::MessageUpdate(update) = text else {
        panic!("a message update")
    };
    assert_eq!(
        delta(&update.assistant_message_event),
        Some((false, "Hi".into()))
    );

    let thought = event(
        r#"{"type":"message_update","assistantMessageEvent":{"type":"thinking_delta","contentIndex":0,"delta":"Think"}}"#,
    );
    let wire::Record::MessageUpdate(update) = thought else {
        panic!("a message update")
    };
    assert_eq!(
        delta(&update.assistant_message_event),
        Some((true, "Think".into()))
    );

    let ignored = event(
        r#"{"type":"message_update","assistantMessageEvent":{"type":"text_end","contentIndex":0,"content":"Hi"}}"#,
    );
    let wire::Record::MessageUpdate(update) = ignored else {
        panic!("a message update")
    };
    assert_eq!(delta(&update.assistant_message_event), None);
}

#[test]
fn agent_end_alone_ends_nothing_and_settled_decides_the_outcome() {
    assert!(matches!(
        event(r#"{"type":"agent_end","messages":[]}"#),
        wire::Record::Ignored
    ));
    let wire::Record::Settled(settled) = event(r#"{"type":"agent_settled","aborted":true}"#) else {
        panic!("settled")
    };
    assert_eq!(
        outcome(settled.aborted, None),
        (TurnOutcome::Interrupted, None)
    );
    let failed = AssistantEnd {
        stop_reason: Some("error".into()),
        error_message: Some("boom".into()),
    };
    assert_eq!(
        outcome(false, Some(&failed)),
        (TurnOutcome::Failed, Some("boom".into()))
    );
    let length = AssistantEnd {
        stop_reason: Some("length".into()),
        error_message: None,
    };
    assert_eq!(
        outcome(false, Some(&length)),
        (
            TurnOutcome::Failed,
            Some("the agent reached its token limit".into())
        )
    );
    assert_eq!(outcome(false, None), (TurnOutcome::Completed, None));
}

#[test]
fn tool_records_map_to_kinds_diffs_and_locations() {
    let read = tool_started(
        "c1",
        "read",
        &serde_json::json!({"path": "src/lib.rs", "offset": 1}),
    );
    assert_eq!(read.name.as_deref(), Some("read"));
    assert_eq!(read.kind, Some(ToolKind::Read));
    assert_eq!(read.status, Some(ToolStatus::InProgress));
    assert_eq!(read.locations.len(), 1);
    assert_eq!(read.locations[0].path, "src/lib.rs");
    assert!(read.diff.is_empty());

    let edit = tool_started(
        "c2",
        "edit",
        &serde_json::json!({"path": "a.txt", "edits": [{"oldText": "old", "newText": "new"}]}),
    );
    assert_eq!(edit.kind, Some(ToolKind::Edit));
    assert_eq!(edit.diff.len(), 1);
    assert_eq!(edit.diff[0].old.as_deref(), Some("old"));
    assert_eq!(edit.diff[0].new, "new");

    let write = tool_started(
        "c3",
        "write",
        &serde_json::json!({"path": "b.txt", "content": "hi"}),
    );
    assert_eq!(write.kind, Some(ToolKind::Edit));
    assert_eq!(write.diff[0].old, None);
    assert_eq!(write.diff[0].new, "hi");

    assert_eq!(
        tool_started("c4", "bash", &serde_json::json!({"command": "ls"})).kind,
        Some(ToolKind::Execute)
    );
    assert_eq!(
        tool_started("c5", "grep", &serde_json::json!({"pattern": "x"})).kind,
        Some(ToolKind::Search)
    );
    assert_eq!(
        tool_started("c6", "webfetch", &serde_json::json!({})).kind,
        Some(ToolKind::Fetch)
    );
    assert_eq!(
        tool_started("c7", "custom", &serde_json::json!({})).kind,
        Some(ToolKind::Other)
    );

    let update = tool_update(
        "c4",
        &serde_json::json!({"content": [{"type": "text", "text": "partial"}]}),
    )
    .expect("output");
    assert_eq!(update.id, "c4");
    assert_eq!(update.output.as_deref(), Some("partial"));
    let end = tool_end(
        "c4",
        &serde_json::json!({"content": [{"type": "text", "text": "done"}]}),
        true,
    );
    assert_eq!(end.status, Some(ToolStatus::Failed));
    assert_eq!(end.output.as_deref(), Some("done"));
}

#[test]
fn unknown_types_and_corrupt_lines_are_reported() {
    assert!(
        matches!(event(r#"{"type":"mystery","x":1}"#), wire::Record::Unknown(kind) if kind == "mystery")
    );
    assert!(wire::parse("not json").is_none());
    let long = format!(
        "{{\"type\":\"message_end\",\"pad\":\"{}\"}}",
        "x".repeat(kg_domain::TEXT_MAX)
    );
    assert!(matches!(
        wire::parse(&long),
        Some(wire::Record::Unreadable { too_long: true })
    ));
    assert!(matches!(
        event(r#"{"type":"agent_start"}"#),
        wire::Record::Ignored
    ));
}

#[test]
fn model_and_effort_options_use_pi_ids_and_leave_off_out_when_it_is_the_only_level() {
    let models: Vec<wire::Model> = serde_json::from_value(serde_json::json!([
        {"id":"qwen4","name":"qwen4","provider":"llama.cpp","input":["text"],"contextWindow":65_536},
        {"id":"astra","name":"astra","provider":"litellm","input":["text","image"],"reasoning":true}
    ]))
    .unwrap();
    let state: wire::State = serde_json::from_value(serde_json::json!({
        "model": {"id":"qwen4","name":"qwen4","provider":"llama.cpp","input":["text"]},
        "thinkingLevel":"high",
        "sessionId":"s1",
        "messageCount":1
    }))
    .unwrap();
    let offered = options(
        &models,
        &["off".into(), "low".into(), "high".into()],
        &state,
        "default",
    );
    assert_eq!(offered.len(), 3);
    assert!(offered[0].is_mode());
    assert_eq!(offered[0].id, "mode");
    assert_eq!(offered[0].value, "default");
    assert!(
        offered[0]
            .values
            .iter()
            .any(|value| value.value == kg_domain::APPROVE_ALL_MODE)
    );
    assert_eq!(offered[1].id, "model");
    assert_eq!(offered[1].category.as_deref(), Some("model"));
    assert_eq!(offered[1].value, "llama.cpp/qwen4");
    assert_eq!(offered[1].values.len(), 2);
    assert_eq!(offered[1].values[0].value, "llama.cpp/qwen4");
    assert_eq!(
        offered[1].values[0].description.as_deref(),
        Some("llama.cpp")
    );
    assert_eq!(offered[2].id, "thought_level");
    assert_eq!(offered[2].category.as_deref(), Some("thought_level"));
    assert_eq!(offered[2].name, "Effort");
    assert_eq!(offered[2].value, "high");
    assert_eq!(
        offered[2]
            .values
            .iter()
            .map(|value| value.value.as_str())
            .collect::<Vec<_>>(),
        ["off", "low", "high"]
    );
    let only_off = options(&models, &["off".into()], &state, "approve_all");
    assert_eq!(only_off.len(), 2);
    assert!(
        only_off.iter().all(|option| option.id != "thought_level"),
        "no effort chip when Pi offers only off"
    );
    assert_eq!(only_off[0].value, kg_domain::APPROVE_ALL_MODE);
    assert!(has_images(models.get(1)));
    assert!(!has_images(models.first()));
}

#[test]
fn usage_skips_null_tokens_and_notices_use_pi_words() {
    let stats: wire::SessionStats = serde_json::from_value(serde_json::json!({
        "contextUsage": {"tokens": 60_000, "contextWindow": 200_000}
    }))
    .unwrap();
    assert_eq!(usage(&stats), Some((60_000, 200_000)));
    let empty: wire::SessionStats = serde_json::from_value(serde_json::json!({
        "contextUsage": {"tokens": null, "contextWindow": 200_000}
    }))
    .unwrap();
    assert_eq!(usage(&empty), None);

    let retry: wire::RetryStart = serde_json::from_value(serde_json::json!({
        "attempt": 1, "maxAttempts": 3, "errorMessage": "529 overloaded"
    }))
    .unwrap();
    assert_eq!(
        retry_notice(&retry),
        kg_domain::EventKind::Notice {
            severity: NoticeSeverity::Warning,
            text: "Retrying (1/3): 529 overloaded".into(),
        }
    );
    let compacted: wire::CompactionEnd = serde_json::from_value(serde_json::json!({
        "reason": "threshold", "result": {"summary": "s"}, "aborted": false, "willRetry": false
    }))
    .unwrap();
    assert_eq!(
        compaction_end_notice(&compacted),
        Some(kg_domain::EventKind::Notice {
            severity: NoticeSeverity::Info,
            text: "Compacted".into(),
        })
    );
    let failed: wire::CompactionEnd = serde_json::from_value(serde_json::json!({
        "reason": "manual", "aborted": false, "errorMessage": "nope"
    }))
    .unwrap();
    assert_eq!(
        compaction_end_notice(&failed),
        Some(kg_domain::EventKind::Notice {
            severity: NoticeSeverity::Error,
            text: "nope".into(),
        })
    );
}

#[test]
fn custom_messages_show_only_when_displayed() {
    let shown: wire::Message = serde_json::from_value(serde_json::json!({
        "role":"custom","content":"hello","display":true
    }))
    .unwrap();
    assert_eq!(custom_text(&shown).as_deref(), Some("hello"));
    let hidden: wire::Message = serde_json::from_value(serde_json::json!({
        "role":"custom","content":"hello","display":false
    }))
    .unwrap();
    assert_eq!(custom_text(&hidden), None);
}

#[test]
fn commands_keep_names_and_descriptions_without_hints() {
    let reply: wire::Commands = serde_json::from_value(serde_json::json!({
        "commands": [{"name":"skill:review","description":"Review code","source":"skill"}]
    }))
    .unwrap();
    let mapped = commands(&reply.commands);
    assert_eq!(mapped.len(), 1);
    assert_eq!(mapped[0].name, "skill:review");
    assert_eq!(mapped[0].description, "Review code");
    assert_eq!(mapped[0].hint, None);
}
