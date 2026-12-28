use std::collections::BTreeSet;

use kg_domain::{EventKind, NoticeSeverity, ThreadOption, ToolCall, ToolStatus};

use super::map;
use super::open::parse;
use super::rpc::Rpc;
use super::wire;
use crate::runtime::Runtime;
use crate::thread::acp::event::AcpEvent;
use crate::thread::acp::seen::{Repeats, Unread};
use crate::thread::acp::transport;

pub(super) struct Session {
    pub(super) models: Vec<wire::Model>,
    pub(super) levels: Vec<String>,
    pub(super) state: wire::State,
    pub(super) mode: String,
    pub(super) options: Vec<ThreadOption>,
    pub(super) last: Option<map::AssistantEnd>,
    pub(super) open_tools: BTreeSet<String>,
    pub(super) truncated: bool,
    pub(super) unread: Unread,
    pub(super) repeats: Repeats,
}

pub(super) async fn handle_record(
    rpc: &Rpc,
    session: &mut Session,
    record: wire::Record,
    events: &async_channel::Sender<AcpEvent>,
    runtime: &Runtime,
) {
    match record {
        wire::Record::MessageUpdate(update) => handle_update(update, events).await,
        wire::Record::MessageEnd(message) => handle_message(session, &message, events).await,
        wire::Record::ToolStart(start) => handle_tool_start(session, start, events).await,
        wire::Record::ToolUpdate(update) => handle_tool_update(session, update, events).await,
        wire::Record::ToolEnd(end) => handle_tool_end(session, end, events).await,
        wire::Record::Settled(event) => settle(rpc, session, event.aborted, events, runtime).await,
        wire::Record::ThinkingLevel(change) => handle_thinking_level(session, change, events).await,
        record @ (wire::Record::RetryStart(_)
        | wire::Record::RetryEnd(_)
        | wire::Record::CompactionStart
        | wire::Record::CompactionEnd(_)
        | wire::Record::ExtensionError(_)
        | wire::Record::ExtensionUi(_)) => handle_announcement(rpc, record, events).await,
        wire::Record::Ignored | wire::Record::Response(_) => {}
        wire::Record::Unreadable { too_long } => mark_unreadable(session, too_long),
        wire::Record::Unknown(kind) => log_unknown(session, &kind),
    }
}

async fn handle_update(update: wire::MessageUpdate, events: &async_channel::Sender<AcpEvent>) {
    if let Some((thought, text)) = map::delta(&update.assistant_message_event) {
        transport::send(
            events,
            AcpEvent::Chunk {
                thought,
                text,
                message_id: None,
            },
        )
        .await;
    }
}

async fn handle_message(
    session: &mut Session,
    message: &wire::Message,
    events: &async_channel::Sender<AcpEvent>,
) {
    if let Some(end) = map::assistant_end(message) {
        session.last = Some(end);
    } else if let Some(text) = map::custom_text(message) {
        transport::send(
            events,
            AcpEvent::Chunk {
                thought: false,
                text,
                message_id: None,
            },
        )
        .await;
    }
}

async fn handle_tool_start(
    session: &mut Session,
    start: wire::ToolStart,
    events: &async_channel::Sender<AcpEvent>,
) {
    session.open_tools.insert(start.tool_call_id.clone());
    send_log(
        events,
        EventKind::Tool(map::tool_started(
            &start.tool_call_id,
            &start.tool_name,
            &start.args,
        )),
    )
    .await;
}

async fn handle_tool_update(
    session: &mut Session,
    update: wire::ToolUpdate,
    events: &async_channel::Sender<AcpEvent>,
) {
    if let Some(tool) = map::tool_update(&update.tool_call_id, &update.partial_result)
        && !session.repeats.repeats(&tool)
    {
        send_log(events, EventKind::Tool(tool)).await;
    }
}

async fn handle_tool_end(
    session: &mut Session,
    end: wire::ToolEnd,
    events: &async_channel::Sender<AcpEvent>,
) {
    session.open_tools.remove(&end.tool_call_id);
    session.repeats.forget(&end.tool_call_id);
    send_log(
        events,
        EventKind::Tool(map::tool_end(&end.tool_call_id, &end.result, end.is_error)),
    )
    .await;
}

async fn handle_thinking_level(
    session: &mut Session,
    change: wire::ThinkingLevel,
    events: &async_channel::Sender<AcpEvent>,
) {
    session.state.thinking_level = change.level;
    let next = map::options(
        &session.models,
        &session.levels,
        &session.state,
        &session.mode,
    );
    if next != session.options {
        session.options = next;
        send_log(
            events,
            EventKind::Options {
                options: session.options.clone(),
            },
        )
        .await;
    }
}

async fn handle_announcement(
    rpc: &Rpc,
    record: wire::Record,
    events: &async_channel::Sender<AcpEvent>,
) {
    match record {
        wire::Record::RetryStart(start) => send_log(events, map::retry_notice(&start)).await,
        wire::Record::RetryEnd(end) => {
            if !end.success
                && let Some(error) = end.final_error
            {
                send_log(events, map::notice(NoticeSeverity::Error, error)).await;
            }
        }
        wire::Record::CompactionStart => {
            send_log(
                events,
                map::notice(NoticeSeverity::Info, "Compacting the conversation"),
            )
            .await;
        }
        wire::Record::CompactionEnd(end) => {
            if let Some(kind) = map::compaction_end_notice(&end) {
                send_log(events, kind).await;
            }
        }
        wire::Record::ExtensionError(error) => {
            send_log(
                events,
                map::notice(
                    NoticeSeverity::Error,
                    format!("{}: {}", error.extension_path, error.error),
                ),
            )
            .await;
        }
        wire::Record::ExtensionUi(ui) => handle_extension(rpc, ui, events).await,
        _ => {}
    }
}

fn mark_unreadable(session: &mut Session, too_long: bool) {
    if too_long {
        session.truncated = true;
    } else {
        session.unread.once("unreadable", || {
            "the agent sent a record kagan could not read".to_owned()
        });
    }
}

fn log_unknown(session: &mut Session, kind: &str) {
    session.unread.once(kind, || {
        format!("the agent sent {kind}, which kagan does not draw yet")
    });
}

async fn settle(
    rpc: &Rpc,
    session: &mut Session,
    aborted: bool,
    events: &async_channel::Sender<AcpEvent>,
    runtime: &Runtime,
) {
    let truncated = std::mem::take(&mut session.truncated);
    let open = std::mem::take(&mut session.open_tools);
    let (outcome, error) = map::outcome(aborted, session.last.take().as_ref());
    if truncated {
        send_log(
            events,
            map::notice(NoticeSeverity::Warning, "a Pi record was too long to read"),
        )
        .await;
    }
    for id in open {
        session.repeats.forget(&id);
        if truncated {
            send_log(
                events,
                EventKind::Tool(ToolCall {
                    id,
                    status: Some(ToolStatus::Failed),
                    output: Some("output too long to read".into()),
                    ..ToolCall::default()
                }),
            )
            .await;
        }
    }
    session.repeats.clear();
    transport::send(events, AcpEvent::TurnDone { outcome, error }).await;
    if let Ok(stats) = rpc.start(wire::Command::GetSessionStats) {
        let events = events.clone();
        runtime
            .spawn(async move {
                if let Ok(Ok(data)) = stats.await
                    && let Ok(stats) = parse::<wire::SessionStats>(data)
                    && let Some((used, size)) = map::usage(&stats)
                {
                    transport::send(&events, AcpEvent::Log(EventKind::Usage { used, size })).await;
                }
            })
            .detach();
    }
}

async fn handle_extension(
    rpc: &Rpc,
    ui: wire::ExtensionUi,
    events: &async_channel::Sender<AcpEvent>,
) {
    match ui.method.as_str() {
        "notify" => {
            if let Some(message) = ui.message.filter(|text| !text.is_empty()) {
                let severity = match ui.notify_type.as_deref() {
                    Some("warning") => NoticeSeverity::Warning,
                    Some("error") => NoticeSeverity::Error,
                    _ => NoticeSeverity::Info,
                };
                send_log(events, map::notice(severity, message)).await;
            }
        }
        method @ ("select" | "confirm" | "input" | "editor") => {
            let _ = rpc.send_raw(wire::Command::ExtensionUiResponse {
                id: ui.id,
                cancelled: true,
            });
            let text = match method {
                "input" | "editor" => "A Pi extension asked for text; chats cannot answer that yet",
                "select" => "A Pi extension asked for a choice; chats cannot answer that yet",
                _ => "A Pi extension asked for a confirmation; chats cannot answer that yet",
            };
            send_log(events, map::notice(NoticeSeverity::Warning, text)).await;
        }
        _ => {}
    }
}

pub(super) async fn send_log(events: &async_channel::Sender<AcpEvent>, kind: EventKind) {
    transport::send(events, AcpEvent::Log(kind)).await;
}
