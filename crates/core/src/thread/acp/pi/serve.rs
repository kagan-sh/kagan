use std::collections::BTreeSet;

use futures::FutureExt as _;
use kg_domain::{EventKind, NoticeSeverity, TurnOutcome};
use serde_json::Value;

use crate::runtime::Runtime;

use super::map;
use super::open::{Opened, parse};
use super::record::{Session, handle_record, send_log};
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
