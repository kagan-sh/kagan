use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt as _;
use serde_json::{Value, json};

use super::rpc::{self, Rpc};
use super::serve::serve;
use super::transport::Progress;
use super::wire;
use crate::runtime::Runtime;
use crate::thread::acp::event::AcpEvent;
use crate::thread::acp::link::AcpCommand;
use crate::thread::acp::start::Launch;
use crate::thread::acp::wire::ContentBlock;

fn runtime() -> (tokio::runtime::Runtime, Runtime) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let handle = Runtime::tokio(runtime.handle().clone());
    (runtime, handle)
}

fn launch() -> Launch {
    Launch {
        program: PathBuf::from("pi"),
        args: Vec::new(),
        cwd: PathBuf::from("."),
        env: Vec::new(),
        session: crate::thread::acp::start::Session {
            opening: crate::thread::acp::start::Opening::New,
            servers: Vec::new(),
            note: None,
            plugin: None,
            allow_native_subagents: false,
            forwarded: crate::thread::AcpForwardedOptions::default(),
        },
        protocol: kg_domain::ChatProtocol::PiRpc,
        adapter: None,
        cli: PathBuf::from("pi"),
    }
}

fn response(kind: &str) -> Value {
    match kind {
        "get_state" => json!({
            "model": {"id": "m", "name": "M", "provider": "p", "input": []},
            "thinkingLevel": "low",
            "sessionId": "ses_1",
            "messageCount": 1,
        }),
        "get_available_models" => json!({"models": []}),
        "get_available_thinking_levels" => json!({"levels": ["low", "high"]}),
        "get_commands" => json!({"commands": []}),
        "prompt" => json!({"disposition": "handled"}),
        _ => json!({}),
    }
}

#[test]
fn records_are_drained_while_an_rpc_response_is_pending() {
    let (tokio_runtime, runtime) = runtime();
    tokio_runtime.block_on(async {
        let (lines_tx, lines_rx) = async_channel::bounded::<String>(64);
        let (outbound, mut outbound_rx) = futures::channel::mpsc::unbounded::<Value>();
        let rpc = Rpc::new(outbound);
        let pending = Arc::clone(&rpc.pending);
        let (records_tx, records) = async_channel::bounded::<wire::Record>(256);
        let reader = tokio::spawn(rpc::read_records(lines_rx, records_tx, pending));
        let (commands_tx, commands) = async_channel::unbounded::<AcpCommand>();
        let (events_tx, _events_rx) = async_channel::unbounded::<AcpEvent>();
        let (prompt_done_tx, prompt_done_rx) = async_channel::bounded::<()>(1);

        let agent = tokio::spawn(async move {
            while let Some(command) = outbound_rx.next().await {
                let kind = command
                    .get("type")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                let id = command.get("id").cloned();
                if kind == "prompt" {
                    for _ in 0..300 {
                        lines_tx
                            .send(json!({"type": "compaction_start"}).to_string())
                            .await
                            .unwrap();
                    }
                }
                if let Some(id) = id {
                    lines_tx
                        .send(
                            json!({
                                "type": "response",
                                "id": id,
                                "success": true,
                                "data": response(&kind),
                            })
                            .to_string(),
                        )
                        .await
                        .unwrap();
                }
                if kind == "prompt" {
                    let _ = prompt_done_tx.send(()).await;
                }
            }
        });

        let launch = launch();
        commands_tx
            .send(AcpCommand::Prompt(vec![ContentBlock::Other]))
            .await
            .unwrap();
        commands_tx.close();
        let result = tokio::time::timeout(
            Duration::from_secs(2),
            serve(
                &rpc,
                &launch,
                records,
                commands,
                &events_tx,
                &runtime,
                Progress::new(),
            ),
        )
        .await
        .expect("the prompt response is reached while records drain");
        assert!(result.is_ok(), "{result:?}");
        tokio::time::timeout(Duration::from_secs(2), prompt_done_rx.recv())
            .await
            .expect("the prompt was answered")
            .unwrap();
        agent.abort();
        let _ = agent.await;
        reader.abort();
        let _ = reader.await;
    });
}
