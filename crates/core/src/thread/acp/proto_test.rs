use futures::channel::mpsc;
use serde_json::{Value, json};

use super::super::wire::{
    RequestPermissionOutcome, RequestPermissionResponse, SessionConfigKind, SessionConfigOption,
    SessionNotification, SessionUpdate, SetSessionConfigOptionRequest, StopReason,
};
use super::*;

#[test]
fn messages_round_trip_with_jsonrpc_framing() {
    let request = Message::Request {
        id: RequestId::Number(7),
        method: "session/prompt".into(),
        params: json!({
            "sessionId": "ses_1",
            "prompt": [{"type": "text", "text": "hi"}],
        }),
    };
    let line = request.to_json().unwrap();
    let value: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(value["jsonrpc"], "2.0");
    assert_eq!(value["id"], 7);
    assert_eq!(value["method"], "session/prompt");
    assert_eq!(parse(&line), Some(request));

    let notification = Message::Notification {
        method: "session/update".into(),
        params: json!({"sessionId": "ses_1"}),
    };
    assert_eq!(parse(&notification.to_json().unwrap()), Some(notification));

    let response = Message::Response {
        id: RequestId::Str("abc".into()),
        result: Ok(json!({"sessionId": "ses_2"})),
    };
    assert_eq!(parse(&response.to_json().unwrap()), Some(response));
}

#[test]
fn malformed_lines_are_not_messages() {
    for line in [
        "not json",
        "[]",
        "{}",
        r#"{"jsonrpc":"1.0","method":"x"}"#,
        r#"{"jsonrpc":"2.0","id":1}"#,
        r#"{"jsonrpc":"2.0","id":1,"method":"x","result":null}"#,
        r#"{"jsonrpc":"2.0","id":1,"result":null,"error":{"code":-1,"message":"x"}}"#,
        r#"{"jsonrpc":"2.0","id":{},"result":null}"#,
    ] {
        assert_eq!(parse(line), None, "{line}");
    }
}

#[test]
fn agent_errors_keep_their_code_and_message() {
    let line = r#"{"jsonrpc":"2.0","id":9,"error":{"code":-32000,"message":"this conversation is gone","data":{"reason":"gone"}}}"#;
    let Some(Message::Response { id, result }) = parse(line) else {
        panic!("a response");
    };
    assert_eq!(id, RequestId::Number(9));
    let Err(error) = result else {
        panic!("an error");
    };
    assert_eq!(error.code.0, -32000);
    assert_eq!(error.message, "this conversation is gone");
    assert_eq!(error.data, Some(json!({"reason": "gone"})));
    assert!(error.to_string().contains("this conversation is gone"));
    assert_eq!(
        RpcError::method_not_found().code,
        ErrorCode::METHOD_NOT_FOUND
    );
}

#[test]
fn responder_writes_an_error_response() {
    let (tx, mut rx) = mpsc::unbounded::<Message>();
    let responder = Responder {
        id: RequestId::Number(7),
        outbound: tx,
    };
    responder
        .respond_error(RpcError::method_not_found())
        .unwrap();
    let message = futures::executor::block_on(rx.next()).unwrap();
    let line = message.to_json().unwrap();
    let value: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(value["jsonrpc"], "2.0");
    assert_eq!(value["id"], 7);
    assert_eq!(value["error"]["code"], -32601);
    assert_eq!(value["error"]["message"], "Method not found");
}

#[test]
fn parses_session_notification() {
    let value = json!({
        "sessionId": "ses_1",
        "update": {
            "sessionUpdate": "agent_message_chunk",
            "content": {"type": "text", "text": "hi"},
        },
    });
    let notification: crate::thread::acp::wire::SessionNotification =
        serde_json::from_value(value).unwrap();
    assert_eq!(notification.update.kind(), "agent_message_chunk");
}

#[test]
fn responses_correlate_while_notifications_are_dispatched() {
    futures::executor::block_on(async {
        let (inbound_tx, inbound_rx) = mpsc::unbounded::<Message>();
        let (outbound_tx, mut outbound_rx) = mpsc::unbounded::<Message>();
        let (connection, mut session_rx, driver) = link(inbound_rx, outbound_tx);
        let server = async {
            let request = outbound_rx.next().await.unwrap();
            let Message::Request { id, method, .. } = request else {
                panic!("a request");
            };
            assert_eq!(method, "test/ping");
            inbound_tx
                .unbounded_send(Message::Notification {
                    method: "session/update".into(),
                    params: json!({
                        "sessionId": "ses_1",
                        "update": {
                            "sessionUpdate": "agent_message_chunk",
                            "content": {"type": "text", "text": "hi"},
                        },
                    }),
                })
                .unwrap();
            inbound_tx
                .unbounded_send(Message::Response {
                    id,
                    result: Ok(json!({"pong": true})),
                })
                .unwrap();
            drop(inbound_tx);
        };
        let client = async {
            let (result, event) = futures::future::join(
                connection.request_value("test/ping", json!({"n": 1})),
                session_rx.next(),
            )
            .await;
            assert_eq!(result.unwrap(), json!({"pong": true}));
            assert!(
                matches!(event, Some(SessionEvent::Notification(notification)) if notification.update.kind() == "agent_message_chunk")
            );
        };
        let ((), (), ()) = futures::join!(driver, server, client);
    });
}

#[test]
fn eof_fails_pending_requests_and_closes_session_stream() {
    futures::executor::block_on(async {
        let (inbound_tx, inbound_rx) = mpsc::unbounded::<Message>();
        let (outbound_tx, mut outbound_rx) = mpsc::unbounded::<Message>();
        let (connection, mut session_rx, driver) = link(inbound_rx, outbound_tx);
        let server = async {
            let first = outbound_rx.next().await.unwrap();
            let second = outbound_rx.next().await.unwrap();
            assert!(matches!(first, Message::Request { .. }));
            assert!(matches!(second, Message::Request { .. }));
            drop(inbound_tx);
        };
        let client = async {
            let prompt = connection.prompt("ses_1", Vec::new());
            let request = connection.request_value("session/load", json!({"sessionId": "ses_1"}));
            let (request, ()) = futures::future::join(request, async {
                prompt.unwrap();
            })
            .await;
            let Err(error) = request else {
                panic!("the request failed");
            };
            assert_eq!(error.message, "Incoming transport closed");
            assert_eq!(error.code, ErrorCode::INTERNAL_ERROR);
            let event = session_rx.next().await;
            assert!(matches!(event, Some(SessionEvent::PromptResponse(Err(_)))));
            assert!(session_rx.next().await.is_none());
        };
        let ((), (), ()) = futures::join!(driver, server, client);
    });
}

#[test]
fn incoming_permission_requests_are_dispatched_or_rejected() {
    futures::executor::block_on(async {
        let (inbound_tx, inbound_rx) = mpsc::unbounded::<Message>();
        let (outbound_tx, mut outbound_rx) = mpsc::unbounded::<Message>();
        let (_connection, mut session_rx, driver) = link(inbound_rx, outbound_tx);
        let server = async {
            inbound_tx
                .unbounded_send(Message::Request {
                    id: RequestId::Number(7),
                    method: "session/request_permission".into(),
                    params: json!({
                        "sessionId": "ses_1",
                        "toolCall": {
                            "toolCallId": "call_1",
                            "title": "Run tests",
                            "kind": "execute",
                        },
                        "options": [
                            {"optionId": "allow_once", "name": "Allow once", "kind": "allow_once"},
                        ],
                    }),
                })
                .unwrap();
            let response = outbound_rx.next().await.unwrap();
            let Message::Response { id, result } = response else {
                panic!("a response");
            };
            assert_eq!(id, RequestId::Number(7));
            assert_eq!(
                result.unwrap(),
                json!({"outcome": {"outcome": "cancelled"}})
            );
            inbound_tx
                .unbounded_send(Message::Request {
                    id: RequestId::Number(8),
                    method: "session/request_permission".into(),
                    params: json!({"sessionId": "ses_1"}),
                })
                .unwrap();
            let response = outbound_rx.next().await.unwrap();
            let Message::Response { id, result } = response else {
                panic!("a response");
            };
            assert_eq!(id, RequestId::Number(8));
            let Err(error) = result else {
                panic!("an error");
            };
            assert_eq!(error.code, ErrorCode::INVALID_PARAMS);
            drop(inbound_tx);
        };
        let client = async {
            let first = session_rx.next().await.unwrap();
            let SessionEvent::Request(request, responder) = first else {
                panic!("a permission request");
            };
            assert_eq!(request.tool_call.id, "call_1");
            assert_eq!(request.options.len(), 1);
            responder
                .respond(RequestPermissionResponse::new(
                    RequestPermissionOutcome::Cancelled,
                ))
                .unwrap();
            assert!(session_rx.next().await.is_none());
        };
        let ((), (), ()) = futures::join!(driver, server, client);
    });
}

#[test]
fn unknown_incoming_requests_are_reported_and_answered() {
    futures::executor::block_on(async {
        let (inbound_tx, inbound_rx) = mpsc::unbounded::<Message>();
        let (outbound_tx, mut outbound_rx) = mpsc::unbounded::<Message>();
        let (_connection, mut session_rx, driver) = link(inbound_rx, outbound_tx);
        let server = async {
            inbound_tx
                .unbounded_send(Message::Request {
                    id: RequestId::Number(9),
                    method: "fs/read_text_file".into(),
                    params: json!({"sessionId": "ses_1", "path": "/tmp/a"}),
                })
                .unwrap();
            let response = outbound_rx.next().await.unwrap();
            let Message::Response { id, result } = response else {
                panic!("a response");
            };
            assert_eq!(id, RequestId::Number(9));
            let Err(error) = result else {
                panic!("an error");
            };
            assert_eq!(error.code, ErrorCode::METHOD_NOT_FOUND);
            drop(inbound_tx);
        };
        let client = async {
            let event = session_rx.next().await.unwrap();
            let SessionEvent::UnknownRequest { method, responder } = event else {
                panic!("an unknown request");
            };
            assert_eq!(method, "fs/read_text_file");
            responder
                .respond_error(RpcError::method_not_found())
                .unwrap();
        };
        let ((), (), ()) = futures::join!(driver, server, client);
    });
}

#[test]
fn prompt_responses_deliver_valid_and_report_malformed() {
    futures::executor::block_on(async {
        let (inbound_tx, inbound_rx) = mpsc::unbounded::<Message>();
        let (outbound_tx, mut outbound_rx) = mpsc::unbounded::<Message>();
        let (connection, mut session_rx, driver) = link(inbound_rx, outbound_tx);
        let server = async {
            for result in [json!({"stopReason": "end_turn"}), json!({})] {
                let message = outbound_rx.next().await.unwrap();
                let Message::Request { id, method, params } = message else {
                    panic!("a request");
                };
                assert_eq!(method, "session/prompt");
                assert_eq!(params["sessionId"], "ses_1");
                inbound_tx
                    .unbounded_send(Message::Response {
                        id,
                        result: Ok(result),
                    })
                    .unwrap();
            }
            drop(inbound_tx);
        };
        let client = async {
            connection.prompt("ses_1", Vec::new()).unwrap();
            match session_rx.next().await.unwrap() {
                SessionEvent::PromptResponse(Ok(response)) => {
                    assert_eq!(response.stop_reason, StopReason::EndTurn);
                }
                _ => panic!("a valid prompt response"),
            }
            connection.prompt("ses_1", Vec::new()).unwrap();
            match session_rx.next().await.unwrap() {
                SessionEvent::PromptResponse(Err(error)) => {
                    assert_eq!(error.code, ErrorCode::INTERNAL_ERROR);
                }
                _ => panic!("a malformed prompt response"),
            }
        };
        let ((), (), ()) = futures::join!(driver, server, client);
    });
}

#[test]
fn cancel_sends_the_session_cancel_notification() {
    futures::executor::block_on(async {
        let (inbound_tx, inbound_rx) = mpsc::unbounded::<Message>();
        let (outbound_tx, mut outbound_rx) = mpsc::unbounded::<Message>();
        let (connection, _session_rx, _driver) = link(inbound_rx, outbound_tx);
        connection.cancel("ses_1").unwrap();
        let message = outbound_rx.next().await.unwrap();
        match message {
            Message::Notification { method, params } => {
                assert_eq!(method, "session/cancel");
                assert_eq!(params, json!({"sessionId": "ses_1"}));
            }
            _ => panic!("a notification"),
        }
        drop(inbound_tx);
    });
}

#[test]
fn wire_forward_compatibility_and_set_config_shape() {
    let notification: SessionNotification = serde_json::from_value(json!({
        "sessionId": "ses_1",
        "update": {"sessionUpdate": "brand_new_update", "anything": 1},
    }))
    .unwrap();
    assert_eq!(notification.update.kind(), "brand_new_update");

    let commands: SessionNotification = serde_json::from_value(json!({
        "sessionId": "ses_1",
        "update": {
            "sessionUpdate": "available_commands_update",
            "availableCommands": [
                {"name": "x", "description": "d", "input": {}},
                {"name": "y", "description": "d"},
            ],
        },
    }))
    .unwrap();
    match commands.update {
        SessionUpdate::AvailableCommandsUpdate(update) => {
            assert_eq!(update.available_commands.len(), 2);
            assert!(
                update.available_commands[0]
                    .input
                    .as_ref()
                    .is_some_and(|input| input.hint.is_none())
            );
            assert!(update.available_commands[1].input.is_none());
        }
        _ => panic!("an available commands update"),
    }

    let option: SessionConfigOption = serde_json::from_value(json!({
        "id": "speed",
        "name": "Speed",
        "type": "future_kind",
        "currentValue": "fast",
    }))
    .unwrap();
    assert!(matches!(option.kind, SessionConfigKind::Other));

    let request = SetSessionConfigOptionRequest::new("ses_1", "model", "opus");
    let params = serde_json::to_value(&request).unwrap();
    assert_eq!(
        params,
        json!({"sessionId": "ses_1", "configId": "model", "value": "opus"})
    );
    assert!(params.get("type").is_none());
}
