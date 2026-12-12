use kg_domain::{AgentTool, InteractionOption, Op, OpError, OpResult, ThreadId, ThreadOp};
use serde_json::{Value, json};

use crate::mcp;

fn fake(op: Op) -> Result<OpResult, OpError> {
    match op {
        Op::Thread(ThreadOp::Tools { .. }) => Ok(OpResult::Tools {
            instructions: Some("Use editor_open to show a file.".into()),
            tools: vec![AgentTool {
                name: "editor_open".into(),
                description: "Open a file".into(),
                input_schema: json!({ "type": "object" }),
            }],
        }),
        Op::Thread(ThreadOp::CallTool { name, input, .. }) if name == "editor_open" => {
            Ok(OpResult::ToolReply {
                text: format!("opened {}", input["path"]),
                is_error: false,
            })
        }
        _ => Err(OpError::NotFound("no such tool".into())),
    }
}

fn mcp(requests: &[Value]) -> Vec<Value> {
    let input = requests
        .iter()
        .map(Value::to_string)
        .collect::<Vec<_>>()
        .join("\n");
    let mut output = Vec::new();
    mcp::run(
        &ThreadId("thr_1".into()),
        input.as_bytes(),
        &mut output,
        fake,
    )
    .unwrap();
    String::from_utf8(output)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

#[test]
fn mcp_legacy_session() {
    let replies = mcp(&[
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize",
                "params": { "protocolVersion": "2025-06-18", "capabilities": {} } }),
        json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
        json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call",
                "params": { "name": "editor_open", "arguments": { "path": "a.rs" } } }),
        json!({ "jsonrpc": "2.0", "id": 4, "method": "tools/call",
                "params": { "name": "missing" } }),
        json!({ "jsonrpc": "2.0", "id": 5, "method": "resources/list" }),
    ]);
    assert_eq!(replies.len(), 5);
    assert_eq!(replies[0]["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(
        replies[0]["result"]["instructions"],
        "Use editor_open to show a file."
    );
    assert_eq!(
        replies[1]["result"]["tools"][0],
        json!({
            "name": "editor_open",
            "description": "Open a file",
            "inputSchema": { "type": "object" }
        })
    );
    assert_eq!(replies[1]["result"]["tools"][1]["name"], "thread_ask");
    assert_eq!(
        replies[2]["result"]["content"],
        json!([{ "type": "text", "text": "opened \"a.rs\"" }])
    );
    assert_eq!(replies[2]["result"]["isError"], false);
    assert_eq!(replies[3]["result"]["isError"], true);
    assert_eq!(replies[3]["result"]["content"][0]["text"], "no such tool");
    assert_eq!(replies[4]["error"]["code"], -32601);
}

#[test]
fn mcp_modern_requests() {
    let meta = |version: &str| json!({ "io.modelcontextprotocol/protocolVersion": version });
    let replies = mcp(&[
        json!({ "jsonrpc": "2.0", "id": "d", "method": "server/discover",
                "params": { "_meta": meta("2026-07-28") } }),
        json!({ "jsonrpc": "2.0", "id": "old", "method": "tools/list",
                "params": { "_meta": meta("1900-01-01") } }),
        json!({ "jsonrpc": "2.0", "id": 7, "method": "initialize",
                "params": { "protocolVersion": "1900-01-01" } }),
    ]);
    let discover = &replies[0]["result"];
    assert_eq!(discover["resultType"], "complete");
    assert_eq!(discover["supportedVersions"][0], "2026-07-28");
    assert_eq!(discover["instructions"], "Use editor_open to show a file.");
    assert_eq!(discover["ttlMs"], 0);
    assert_eq!(replies[1]["id"], "old");
    assert_eq!(replies[1]["error"]["code"], -32022);
    assert_eq!(
        replies[1]["error"]["data"]["supported"],
        json!(["2026-07-28"])
    );
    assert_eq!(replies[2]["result"]["protocolVersion"], "2025-11-25");
}

#[test]
fn mcp_bad_json() {
    let mut output = Vec::new();
    mcp::run(
        &ThreadId("thr_1".into()),
        "not json\n".as_bytes(),
        &mut output,
        fake,
    )
    .unwrap();
    let reply: Value = serde_json::from_slice(&output).unwrap();
    assert_eq!(reply["id"], Value::Null);
    assert_eq!(reply["error"]["code"], -32700);
}
#[test]
fn mcp_passes_skill_load_through_the_thread_context() {
    let request = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "skill_load", "arguments": { "name": "kg-cli" } } }).to_string();
    let mut output = Vec::new();
    mcp::run(
        &ThreadId("thr_1".into()),
        request.as_bytes(),
        &mut output,
        |op| {
            assert_eq!(
                op,
                Op::Thread(ThreadOp::CallTool {
                    id: ThreadId("thr_1".into()),
                    name: "skill_load".into(),
                    input: json!({"name": "kg-cli"})
                })
            );
            Ok(OpResult::ToolReply {
                text: "skill body and files".into(),
                is_error: false,
            })
        },
    )
    .unwrap();
    let response: Value = serde_json::from_slice(&output).unwrap();
    assert_eq!(
        response["result"]["content"][0]["text"],
        "skill body and files"
    );
}

#[test]
fn a_request_line_over_the_cap_is_answered_and_the_next_one_works() {
    let long = "x".repeat(usize::try_from(mcp::LINE_MAX).unwrap() + 1);
    let tools = json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" });
    let input = format!("{long}\n{tools}\n");
    let mut output = Vec::new();
    mcp::run(
        &ThreadId("thr_1".into()),
        input.as_bytes(),
        &mut output,
        fake,
    )
    .unwrap();
    let replies: Vec<Value> = String::from_utf8(output)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(replies.len(), 2, "the rest of the long line is dropped");
    assert_eq!(replies[0]["error"]["code"], -32600);
    assert!(
        replies[1]["result"]["tools"]
            .as_array()
            .is_some_and(|tools| !tools.is_empty()),
        "the next request still answers: {replies:?}"
    );
}

#[test]
fn mcp_advertises_thread_ask_with_schema() {
    let replies = mcp(&[json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" })]);
    let tools = replies[0]["result"]["tools"].as_array().unwrap();
    let ask = tools
        .iter()
        .find(|tool| tool["name"] == "thread_ask")
        .expect("thread_ask must be advertised");
    assert_eq!(
        ask["description"],
        "Ask the person a multiple-choice question in the kagan UI instead of plain text. Waits for their answer and returns the chosen option."
    );
    let schema = &ask["inputSchema"];
    assert_eq!(schema["type"], "object");
    assert_eq!(schema["required"], json!(["title", "options"]));
    assert_eq!(schema["properties"]["title"]["type"], "string");
    assert_eq!(schema["properties"]["options"]["type"], "array");
    assert_eq!(schema["properties"]["options"]["minItems"], 2);
    assert_eq!(
        schema["properties"]["options"]["items"]["required"],
        json!(["id", "label"])
    );
    assert_eq!(schema["properties"]["other"]["type"], "boolean");
    assert_eq!(schema["properties"]["other"]["default"], false);
    assert_eq!(schema["properties"]["thread_id"]["type"], "string");
}

#[test]
fn mcp_dispatches_thread_ask_and_returns_chosen_option() {
    let request = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {
            "name": "thread_ask",
            "arguments": {
                "title": "Which database?",
                "options": [
                    { "id": "sqlite", "label": "SQLite", "description": "Single local file" },
                    { "id": "postgres", "label": "Postgres" }
                ],
                "other": true
            }
        }
    })
    .to_string();
    let mut output = Vec::new();
    mcp::run(
        &ThreadId("thr_1".into()),
        request.as_bytes(),
        &mut output,
        |op| {
            assert_eq!(
                op,
                Op::Thread(ThreadOp::Ask {
                    id: ThreadId("thr_1".into()),
                    title: "Which database?".into(),
                    options: vec![
                        InteractionOption {
                            id: "sqlite".into(),
                            label: "SQLite".into(),
                            description: Some("Single local file".into()),
                            role: None,
                        },
                        InteractionOption {
                            id: "postgres".into(),
                            label: "Postgres".into(),
                            description: None,
                            role: None,
                        },
                    ],
                    describe: Vec::new(),
                    other: true,
                    fields: None,
                })
            );
            Ok(OpResult::Answered {
                option: "sqlite".into(),
                text: "SQLite".into(),
            })
        },
    )
    .unwrap();
    let response: Value = serde_json::from_slice(&output).unwrap();
    assert_eq!(response["result"]["isError"], false);
    assert_eq!(response["result"]["content"][0]["text"], "SQLite");
}

#[test]
fn mcp_thread_ask_handles_override_cancel_and_empty_options() {
    let requests = [
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {
                "name": "thread_ask",
                "arguments": {
                    "title": "Proceed?",
                    "options": [
                        { "id": "yes", "label": "Yes" },
                        { "id": "no", "label": "No" }
                    ],
                    "thread_id": "thr_override"
                }
            }
        }),
        json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {
                "name": "thread_ask",
                "arguments": {
                    "title": "Empty?",
                    "options": []
                }
            }
        }),
        json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "thread_ask",
                "arguments": {
                    "title": "One?",
                    "options": [{ "id": "only", "label": "Only" }]
                }
            }
        }),
    ];
    let input = requests
        .iter()
        .map(Value::to_string)
        .collect::<Vec<_>>()
        .join("\n");
    let mut output = Vec::new();
    mcp::run(
        &ThreadId("thr_1".into()),
        input.as_bytes(),
        &mut output,
        |op| match op {
            Op::Thread(ThreadOp::Ask { id, .. }) => {
                assert_eq!(id, ThreadId("thr_override".into()));
                Ok(OpResult::Answered {
                    option: InteractionOption::CANCEL.into(),
                    text: String::new(),
                })
            }
            other => panic!("unexpected op: {other:?}"),
        },
    )
    .unwrap();
    let replies: Vec<Value> = String::from_utf8(output)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(replies[0]["result"]["isError"], false);
    assert_eq!(replies[0]["result"]["content"][0]["text"], "cancelled");
    assert_eq!(replies[1]["result"]["isError"], true);
    assert!(
        replies[1]["result"]["content"][0]["text"]
            .as_str()
            .is_some_and(|text| text.contains("at least two options"))
    );
    assert_eq!(replies[2]["result"]["isError"], true);
    assert!(
        replies[2]["result"]["content"][0]["text"]
            .as_str()
            .is_some_and(|text| text.contains("at least two options"))
    );
}
