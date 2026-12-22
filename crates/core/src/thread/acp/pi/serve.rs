use std::collections::BTreeSet;

use futures::FutureExt as _;
use kg_domain::{EventKind, NoticeSeverity, ThreadOption, ToolCall, ToolStatus, TurnOutcome};
use serde_json::Value;

use crate::runtime::Runtime;

use super::map;
use super::open::{Opened, parse};
use super::rpc::Rpc;
use super::wire;
use crate::thread::acp::event::{AcpEvent, Replay, SessionSupport};
use crate::thread::acp::link::{AcpCommand, FileSupport};
use crate::thread::acp::seen::{Repeats, Unread};
use crate::thread::acp::start::Launch;
use crate::thread::acp::startup::{self, Stop, Timing};
use crate::thread::acp::transport;
use crate::thread::acp::transport::Progress;
use crate::thread::acp::wire::ContentBlock;

struct Session {
    models: Vec<wire::Model>,
    levels: Vec<String>,
    state: wire::State,
    options: Vec<ThreadOption>,
    last: Option<map::AssistantEnd>,
    open_tools: BTreeSet<String>,
    truncated: bool,
    unread: Unread,
    repeats: Repeats,
}

pub(super) async fn serve(
    rpc: &Rpc,
    launch: &Launch,
    records: async_channel::Receiver<wire::Record>,
    commands: async_channel::Receiver<AcpCommand>,
    events: &async_channel::Sender<AcpEvent>,
    runtime: &Runtime,
    progress: Progress,
) -> Result<(), String> {
    let mut session = open_session(rpc, launch, events, runtime, progress).await?;
    loop {
        let step = futures::select_biased! {
            command = commands.recv().fuse() => Step::Command(command),
            record = records.recv().fuse() => Step::Record(record),
        };
        match step {
            Step::Command(Err(_)) => {
                let _ = rpc.send_forget(wire::Command::Abort);
                return Ok(());
            }
            Step::Command(Ok(AcpCommand::Prompt(blocks))) => {
                send_prompt(rpc, blocks, events).await;
            }
            Step::Command(Ok(AcpCommand::Cancel)) => {
                let _ = rpc.send_forget(wire::Command::Abort);
            }
            Step::Command(Ok(AcpCommand::SetOption { option, value })) => {
                choose(rpc, &mut session, &option, &value, events).await;
            }
            Step::Record(Ok(record)) => {
                handle_record(rpc, &mut session, record, events).await;
            }
            Step::Record(Err(_)) => return Ok(()),
        }
    }
}

async fn open_session(
    rpc: &Rpc,
    launch: &Launch,
    events: &async_channel::Sender<AcpEvent>,
    runtime: &Runtime,
    progress: Progress,
) -> Result<Session, String> {
    let work_progress = progress.clone();
    let opened = match startup::watch(
        super::open::open(rpc, &work_progress),
        progress,
        events,
        runtime,
        Timing::from_env(),
    )
    .await
    {
        Ok(opened) => opened,
        Err(Stop::Failed(error)) => return Err(error),
        Err(Stop::Timeout(timeout)) => return Err(timeout.to_string()),
    };
    let pinned = super::open::pinned_options(&launch.args);
    let Opened {
        state,
        models,
        levels,
        commands: offered,
    } = opened;
    let restored = super::open::restored(&launch.session.opening, &state);
    let no_model = state
        .model
        .as_ref()
        .is_none_or(|model| model.provider == "unknown" || model.id.is_empty());
    let files = FileSupport {
        images: map::has_images(state.model.as_ref()),
        embedded: false,
    };
    let options = map::options(&models, &levels, &state);
    let session = Session {
        models,
        levels,
        options: options.clone(),
        state,
        last: None,
        open_tools: BTreeSet::new(),
        truncated: false,
        unread: Unread::default(),
        repeats: Repeats::default(),
    };
    transport::send(
        events,
        AcpEvent::Session {
            id: session.state.session_id.clone(),
            restored,
            options,
            support: SessionSupport {
                files,
                note: true,
                forks: false,
            },
            replay: Replay::default(),
            pinned,
        },
    )
    .await;
    if no_model {
        send_log(
            events,
            map::notice(
                NoticeSeverity::Error,
                "Pi has no model it can use; check pi auth or the line's --model",
            ),
        )
        .await;
    }
    if !offered.is_empty() {
        send_log(
            events,
            EventKind::Commands {
                commands: map::commands(&offered),
            },
        )
        .await;
    }
    Ok(session)
}

enum Step {
    Command(Result<AcpCommand, async_channel::RecvError>),
    Record(Result<wire::Record, async_channel::RecvError>),
}

async fn send_prompt(
    rpc: &Rpc,
    blocks: Vec<ContentBlock>,
    events: &async_channel::Sender<AcpEvent>,
) {
    let (message, images) = prompt_parts(blocks);
    match rpc.request(wire::Command::Prompt { message, images }).await {
        Ok(data) => {
            if data.get("disposition").and_then(Value::as_str) == Some("handled") {
                transport::send(
                    events,
                    AcpEvent::TurnDone {
                        outcome: TurnOutcome::Completed,
                        error: None,
                    },
                )
                .await;
            }
        }
        Err(error) => {
            transport::send(
                events,
                AcpEvent::TurnDone {
                    outcome: TurnOutcome::Failed,
                    error: Some(error),
                },
            )
            .await;
        }
    }
}

fn prompt_parts(blocks: Vec<ContentBlock>) -> (String, Vec<wire::PromptImage>) {
    let mut text = Vec::new();
    let mut images = Vec::new();
    for block in blocks {
        match block {
            ContentBlock::Text(content) => text.push(content.text),
            ContentBlock::Image(image) => images.push(wire::PromptImage {
                kind: "image",
                data: image.data,
                mime_type: image.mime_type,
            }),
            ContentBlock::ResourceLink(link) => {
                text.push(format!("{} ({})", link.name, link.uri));
            }
            ContentBlock::Resource(_) | ContentBlock::Other => {}
        }
    }
    (text.join("\n"), images)
}

async fn choose(
    rpc: &Rpc,
    session: &mut Session,
    option: &str,
    value: &str,
    events: &async_channel::Sender<AcpEvent>,
) {
    let result = if option == map::MODEL {
        let Some((provider, model_id)) = map::model_parts(value) else {
            send_log(
                events,
                map::notice(
                    NoticeSeverity::Warning,
                    format!("the agent did not change {option}: {value} names no provider"),
                ),
            )
            .await;
            return;
        };
        set_model(rpc, session, provider, model_id).await
    } else if option == map::EFFORT {
        set_effort(rpc, session, value).await
    } else {
        return;
    };
    match result {
        Ok(()) => {
            send_log(
                events,
                EventKind::Options {
                    options: session.options.clone(),
                },
            )
            .await;
        }
        Err(error) => {
            send_log(
                events,
                map::notice(
                    NoticeSeverity::Warning,
                    format!("the agent did not change {option}: {error}"),
                ),
            )
            .await;
        }
    }
}

async fn set_model(
    rpc: &Rpc,
    session: &mut Session,
    provider: &str,
    model_id: &str,
) -> Result<(), String> {
    rpc.request(wire::Command::SetModel {
        provider: provider.to_owned(),
        model_id: model_id.to_owned(),
    })
    .await?;
    let levels: wire::Levels = parse(
        rpc.request(wire::Command::GetAvailableThinkingLevels)
            .await?,
    )?;
    let state: wire::State = parse(rpc.request(wire::Command::GetState).await?)?;
    session.levels = levels.levels;
    session.state = state;
    session.options = map::options(&session.models, &session.levels, &session.state);
    Ok(())
}

async fn set_effort(rpc: &Rpc, session: &mut Session, level: &str) -> Result<(), String> {
    rpc.request(wire::Command::SetThinkingLevel {
        level: level.to_owned(),
    })
    .await?;
    level.clone_into(&mut session.state.thinking_level);
    session.options = map::options(&session.models, &session.levels, &session.state);
    Ok(())
}

async fn handle_record(
    rpc: &Rpc,
    session: &mut Session,
    record: wire::Record,
    events: &async_channel::Sender<AcpEvent>,
) {
    match record {
        wire::Record::MessageUpdate(update) => handle_update(update, events).await,
        wire::Record::MessageEnd(message) => handle_message(session, &message, events).await,
        wire::Record::ToolStart(start) => handle_tool_start(session, start, events).await,
        wire::Record::ToolUpdate(update) => handle_tool_update(session, update, events).await,
        wire::Record::ToolEnd(end) => handle_tool_end(session, end, events).await,
        wire::Record::Settled(event) => settle(rpc, session, event.aborted, events).await,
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
    let next = map::options(&session.models, &session.levels, &session.state);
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
    transport::send(events, AcpEvent::TurnDone { outcome, error }).await;
    if let Ok(data) = rpc.request(wire::Command::GetSessionStats).await
        && let Ok(stats) = parse::<wire::SessionStats>(data)
        && let Some((used, size)) = map::usage(&stats)
    {
        send_log(events, EventKind::Usage { used, size }).await;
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

async fn send_log(events: &async_channel::Sender<AcpEvent>, kind: EventKind) {
    transport::send(events, AcpEvent::Log(kind)).await;
}
