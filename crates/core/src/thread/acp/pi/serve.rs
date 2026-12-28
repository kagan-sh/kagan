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
    let mut buffered = Vec::new();
    let session = open_session(
        rpc,
        launch,
        &records,
        &mut buffered,
        events,
        runtime,
        progress,
    )
    .await?;
    let mut serving = Serving {
        rpc,
        session,
        records: &records,
        events,
        runtime,
    };
    for record in buffered {
        serving.record(record).await;
    }
    loop {
        let record_rx = serving.records;
        let step = futures::select_biased! {
            command = commands.recv().fuse() => Step::Command(command),
            record = record_rx.recv().fuse() => Step::Record(record),
        };
        match step {
            Step::Command(Err(_)) => {
                let _ = serving.rpc.send_forget(wire::Command::Abort);
                return Ok(());
            }
            Step::Command(Ok(AcpCommand::Prompt(blocks))) => {
                serving.send_prompt(blocks).await;
            }
            Step::Command(Ok(AcpCommand::Cancel)) => {
                let _ = serving.rpc.send_forget(wire::Command::Abort);
            }
            Step::Command(Ok(AcpCommand::SetOption { option, value })) => {
                serving.choose(&option, &value).await;
            }
            Step::Record(Ok(record)) => {
                serving.record(record).await;
            }
            Step::Record(Err(_)) => return Ok(()),
        }
    }
}

struct Serving<'a> {
    rpc: &'a Rpc,
    session: Session,
    records: &'a async_channel::Receiver<wire::Record>,
    events: &'a async_channel::Sender<AcpEvent>,
    runtime: &'a Runtime,
}

impl Serving<'_> {
    async fn record(&mut self, record: wire::Record) {
        handle_record(
            self.rpc,
            &mut self.session,
            record,
            self.events,
            self.runtime,
        )
        .await;
    }

    async fn request(&mut self, command: wire::Command) -> Result<Value, String> {
        let mut response = Box::pin(self.rpc.start(command)?);
        let records = self.records;
        let mut records_open = true;
        loop {
            if !records_open {
                return response
                    .as_mut()
                    .await
                    .map_err(|_| "the agent ended".to_owned())
                    .and_then(|result| result);
            }
            futures::select_biased! {
                result = response.as_mut().fuse() => {
                    return result
                        .map_err(|_| "the agent ended".to_owned())
                        .and_then(|result| result);
                }
                record = records.recv().fuse() => match record {
                    Ok(record) => self.record(record).await,
                    Err(_) => records_open = false,
                },
            }
        }
    }

    async fn send_prompt(&mut self, blocks: Vec<ContentBlock>) {
        let (message, images) = prompt_parts(blocks);
        match self
            .request(wire::Command::Prompt { message, images })
            .await
        {
            Ok(data) => {
                if data.get("disposition").and_then(Value::as_str) == Some("handled") {
                    transport::send(
                        self.events,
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
                    self.events,
                    AcpEvent::TurnDone {
                        outcome: TurnOutcome::Failed,
                        error: Some(error),
                    },
                )
                .await;
            }
        }
    }

    async fn choose(&mut self, option: &str, value: &str) {
        if option == kg_domain::MODE_CATEGORY {
            self.choose_mode(value).await;
            return;
        }
        let result = if option == map::MODEL {
            let Some((provider, model_id)) = map::model_parts(value) else {
                send_log(
                    self.events,
                    map::notice(
                        NoticeSeverity::Warning,
                        format!("the agent did not change {option}: {value} names no provider"),
                    ),
                )
                .await;
                return;
            };
            self.set_model(provider, model_id).await
        } else if option == map::EFFORT {
            self.set_effort(value).await
        } else {
            return;
        };
        match result {
            Ok(()) => {
                send_log(
                    self.events,
                    EventKind::Options {
                        options: self.session.options.clone(),
                    },
                )
                .await;
            }
            Err(error) => {
                send_log(
                    self.events,
                    map::notice(
                        NoticeSeverity::Warning,
                        format!("the agent did not change {option}: {error}"),
                    ),
                )
                .await;
            }
        }
    }

    async fn choose_mode(&mut self, value: &str) {
        let Some(known) = self
            .session
            .options
            .iter()
            .find(|option| option.is_mode())
            .cloned()
        else {
            return;
        };
        if known.value == value || !known.offers(value) {
            return;
        }
        value.clone_into(&mut self.session.mode);
        if let Some(mode) = self
            .session
            .options
            .iter_mut()
            .find(|option| option.is_mode())
        {
            value.clone_into(&mut mode.value);
        }
        send_log(
            self.events,
            EventKind::Options {
                options: self.session.options.clone(),
            },
        )
        .await;
    }

    async fn set_model(&mut self, provider: &str, model_id: &str) -> Result<(), String> {
        self.request(wire::Command::SetModel {
            provider: provider.to_owned(),
            model_id: model_id.to_owned(),
        })
        .await?;
        let levels: wire::Levels = parse(
            self.request(wire::Command::GetAvailableThinkingLevels)
                .await?,
        )?;
        let state: wire::State = parse(self.request(wire::Command::GetState).await?)?;
        self.session.levels = levels.levels;
        self.session.state = state;
        self.refresh_options();
        Ok(())
    }

    async fn set_effort(&mut self, level: &str) -> Result<(), String> {
        self.request(wire::Command::SetThinkingLevel {
            level: level.to_owned(),
        })
        .await?;
        level.clone_into(&mut self.session.state.thinking_level);
        self.refresh_options();
        Ok(())
    }

    fn refresh_options(&mut self) {
        self.session.options = map::options(
            &self.session.models,
            &self.session.levels,
            &self.session.state,
            &self.session.mode,
        );
    }
}

async fn open_session(
    rpc: &Rpc,
    launch: &Launch,
    records: &async_channel::Receiver<wire::Record>,
    buffered: &mut Vec<wire::Record>,
    events: &async_channel::Sender<AcpEvent>,
    runtime: &Runtime,
    progress: Progress,
) -> Result<Session, String> {
    let work_progress = progress.clone();
    let mut watch = Box::pin(startup::watch(
        super::open::open(rpc, &work_progress),
        progress,
        events,
        runtime,
        Timing::from_env(),
    ));
    let mut records_open = true;
    let opened = loop {
        if !records_open {
            break watch.as_mut().await;
        }
        let next = records.recv();
        futures::pin_mut!(next);
        match futures::future::select(watch.as_mut(), next).await {
            futures::future::Either::Left((result, _)) => break result,
            futures::future::Either::Right((Ok(record), _)) => buffered.push(record),
            futures::future::Either::Right((Err(_), _)) => records_open = false,
        }
    };
    let opened = match opened {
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
    let mode = "default".to_owned();
    let options = map::options(&models, &levels, &state, &mode);
    let session = Session {
        models,
        levels,
        mode,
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
