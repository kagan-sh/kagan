use std::ffi::OsString;

use serde::de::DeserializeOwned;
use serde_json::Value;

use super::map;
use super::rpc::Rpc;
use super::wire::{self};
use crate::thread::acp::event::Restored;
use crate::thread::acp::start::Opening;
use crate::thread::acp::transport::Progress;

pub(super) struct Opened {
    pub(super) state: wire::State,
    pub(super) models: Vec<wire::Model>,
    pub(super) levels: Vec<String>,
    pub(super) commands: Vec<wire::CommandInfo>,
}

pub(super) async fn open(rpc: &Rpc, progress: &Progress) -> Result<Opened, String> {
    let state = rpc.request(wire::Command::GetState).await?;
    progress.bump();
    let state = parse(state)?;
    let models = rpc.request(wire::Command::GetAvailableModels).await?;
    progress.bump();
    let models: wire::Models = parse(models)?;
    let levels = rpc
        .request(wire::Command::GetAvailableThinkingLevels)
        .await?;
    progress.bump();
    let levels: wire::Levels = parse(levels)?;
    let commands = rpc.request(wire::Command::GetCommands).await?;
    progress.bump();
    let commands: wire::Commands = parse(commands)?;
    Ok(Opened {
        state,
        models: models.models,
        levels: levels.levels,
        commands: commands.commands,
    })
}

pub(super) fn parse<T: DeserializeOwned>(value: Value) -> Result<T, String> {
    serde_json::from_value(value).map_err(|error| format!("Pi sent a bad answer: {error}"))
}

pub(super) fn restored(opening: &Opening, state: &wire::State) -> Restored {
    match opening {
        Opening::Load(conversation) if state.message_count > 0 => Restored::Loaded,
        Opening::Load(conversation) => Restored::Refused(format!(
            "Pi had no saved session {conversation} in this folder, so the chat starts a new one"
        )),
        Opening::New | Opening::Fork { .. } => Restored::New,
    }
}

pub(super) fn pinned_options(args: &[OsString]) -> Vec<String> {
    const LEVELS: &[&str] = &["off", "minimal", "low", "medium", "high", "xhigh", "max"];
    let mut pinned = Vec::new();
    let mut pin = |id: &str| {
        if !pinned.iter().any(|known| known == id) {
            pinned.push(id.to_owned());
        }
    };
    let mut index = 0;
    while index < args.len() {
        let arg = args[index].to_string_lossy();
        let (flag, inline) = match arg.split_once('=') {
            Some((flag, value)) => (flag, Some(value)),
            None => (arg.as_ref(), None),
        };
        match flag {
            "--model" | "--models" => {
                pin(map::MODEL);
                let value = inline.or_else(|| args.get(index + 1).and_then(|v| v.to_str()));
                if value.is_some_and(|value| {
                    value.split(',').any(|part| {
                        part.rsplit_once(':')
                            .is_some_and(|(_, level)| LEVELS.contains(&level))
                    })
                }) {
                    pin(map::EFFORT);
                }
                if inline.is_none() {
                    index += 1;
                }
            }
            "--thinking" => {
                pin(map::EFFORT);
                if inline.is_none() {
                    index += 1;
                }
            }
            _ => {}
        }
        index += 1;
    }
    pinned
}
