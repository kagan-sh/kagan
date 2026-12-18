use std::collections::BTreeMap;

use gpui::{App, AsyncApp, Entity, Task};
use kg_core::Workspace;
use kg_domain::{KeyPlatform, KeymapAction, OpResult, PluginId, PluginKeymap, ProjectId, ThreadId};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::ask::{Job, ask};
use crate::{PluginHost, Result};

#[derive(Clone, PartialEq, gpui::Action)]
#[action(no_json)]
pub struct RunCommand {
    plugin: PluginId,
    command: String,
}

impl RunCommand {
    #[must_use]
    pub fn new(plugin: PluginId, command: String) -> Self {
        Self { plugin, command }
    }

    #[must_use]
    pub fn plugin(&self) -> &PluginId {
        &self.plugin
    }
    #[must_use]
    pub fn command(&self) -> &str {
        &self.command
    }
}

pub(crate) struct StartedCommand {
    pub(crate) activation: Option<u64>,
}

pub(crate) const BINDINGS: &str = "$hotkeys";

pub(crate) const DESCRIPTION_CAP: usize = 200;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CommandWhen {
    #[default]
    Always,
    Thread,
    Project,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each placement flag is an independent manifest key"
)]
pub(crate) struct Command {
    pub(crate) id: String,
    pub(crate) title: String,
    #[serde(default)]
    pub(crate) description: Option<String>,
    #[serde(default)]
    pub(crate) icon: Option<String>,
    #[serde(default)]
    pub(crate) key: Option<String>,
    #[serde(default)]
    pub(crate) when: CommandWhen,
    #[serde(default)]
    pub(crate) header: bool,
    #[serde(default)]
    pub(crate) menu: bool,
    #[serde(default)]
    pub(crate) prompt: bool,
    #[serde(default)]
    pub(crate) settings: bool,
}

/// Where a command's key comes from. A key the person saved is bound before any manifest's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum KeySource {
    Saved,
    Manifest,
}

#[derive(Clone, Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each placement flag is an independent manifest key"
)]
pub struct CommandContribution {
    pub plugin: PluginId,
    pub id: String,
    pub title: String,
    pub description: Option<String>,
    pub icon: Option<String>,
    pub key: Option<String>,
    pub when: CommandWhen,
    pub header: bool,
    pub menu: bool,
    pub prompt: bool,
    pub settings: bool,
    pub source: KeySource,
}

impl CommandContribution {
    /// The name `kg keymap` gives this command.
    #[must_use]
    pub fn action(&self) -> String {
        format!("{}:{}", self.plugin, self.id)
    }

    fn of(
        plugin: &PluginId,
        command: &Command,
        bindings: &BTreeMap<String, Option<String>>,
    ) -> Self {
        let (key, source) = match bindings.get(&command.id) {
            Some(saved) => (saved.clone(), KeySource::Saved),
            None => (command.key.clone(), KeySource::Manifest),
        };
        Self {
            plugin: plugin.clone(),
            id: command.id.clone(),
            title: command.title.clone(),
            description: command.description.clone(),
            icon: command.icon.clone(),
            key,
            when: command.when,
            header: command.header,
            menu: command.menu,
            prompt: command.prompt,
            settings: command.settings,
            source,
        }
    }
}

impl PluginHost {
    #[must_use]
    pub fn commands(&self) -> Vec<CommandContribution> {
        self.active
            .iter()
            .flat_map(|(plugin, active)| {
                active
                    .manifest
                    .commands
                    .iter()
                    .map(|command| CommandContribution::of(plugin, command, &active.bindings))
            })
            .collect()
    }

    #[must_use]
    pub fn command_running(&self, plugin: &PluginId, command: &str) -> bool {
        let activation = self.activation(plugin);
        self.running_commands
            .get(plugin)
            .and_then(|commands| commands.get(command))
            .is_some_and(|running| running.activation == activation && running.count > 0)
    }

    pub(crate) fn command_started(
        &mut self,
        plugin: &PluginId,
        command: &str,
        cx: &mut gpui::Context<Self>,
    ) -> Option<StartedCommand> {
        let known = self.active.get(plugin).is_some_and(|active| {
            active
                .manifest
                .commands
                .iter()
                .any(|item| item.id == command)
        });
        if !known {
            return None;
        }
        let activation = self.activation(plugin);
        let running = self
            .running_commands
            .entry(plugin.clone())
            .or_default()
            .entry(command.to_owned())
            .or_insert(super::host::RunningCommand {
                activation,
                count: 0,
            });
        if running.activation == activation {
            running.count += 1;
        } else {
            running.activation = activation;
            running.count = 1;
        }
        cx.notify();
        Some(StartedCommand { activation })
    }

    pub(crate) fn command_finished(
        &mut self,
        plugin: &PluginId,
        command: &str,
        activation: Option<u64>,
        cx: &mut gpui::Context<Self>,
    ) {
        if let Some(commands) = self.running_commands.get_mut(plugin) {
            if let Some(running) = commands.get_mut(command)
                && running.activation == activation
            {
                running.count = running.count.saturating_sub(1);
                if running.count == 0 {
                    commands.remove(command);
                }
            }
            if commands.is_empty() {
                self.running_commands.remove(plugin);
            }
        }
        cx.notify();
    }

    pub fn dispatch_command(
        host: &Entity<Self>,
        plugin: &PluginId,
        command: &str,
        thread_id: Option<ThreadId>,
        project_id: Option<ProjectId>,
        cx: &mut App,
    ) -> Task<Result<OpResult>> {
        let (host, plugin, command) = (host.clone(), plugin.clone(), command.to_owned());
        let counted = host.update(cx, |host, cx| host.command_started(&plugin, &command, cx));
        let tracked = (host.clone(), plugin.clone(), command.clone());
        let run = cx.spawn(async move |cx| {
            host.update(cx, |host, _| {
                let active = host.active.get(&plugin).ok_or_else(|| {
                    kg_domain::OpError::NotFound(format!("plugin {plugin} is not enabled"))
                })?;
                let command = active
                    .manifest
                    .commands
                    .iter()
                    .find(|item| item.id == command)
                    .ok_or_else(|| {
                        kg_domain::OpError::NotFound(format!(
                            "plugin {plugin} has no command {command}"
                        ))
                    })?;
                let allowed = match command.when {
                    CommandWhen::Always => true,
                    CommandWhen::Thread => thread_id.is_some(),
                    CommandWhen::Project => project_id.is_some(),
                };
                if allowed {
                    Ok(())
                } else {
                    Err(kg_domain::OpError::Invalid(format!(
                        "command {} needs a {:?} on screen",
                        command.id, command.when
                    )))
                }
            })?;
            let job = Job::Command {
                command: &command,
                thread_id: &thread_id,
                project_id: &project_id,
            };
            ask(&host, &plugin, &job, cx)
                .await
                .map_err(kg_domain::OpError::from)?
                .map_err(kg_domain::OpError::Failed)
                .map(|_| OpResult::Done)
        });
        let Some(started) = counted else {
            return run;
        };
        cx.spawn(async move |cx| {
            let result = run.await;
            let (host, plugin, command) = tracked;
            host.update(cx, |host, cx| {
                host.command_finished(&plugin, &command, started.activation, cx);
            });
            result
        })
    }
}

pub(crate) fn checked_key(key: &str, platform: KeyPlatform) -> Result<String> {
    if key.trim().is_empty() {
        return Err(kg_domain::OpError::Invalid("key cannot be empty".into()));
    }
    key.split_whitespace()
        .map(|key| {
            kg_core::parse_chord(key, platform)
                .map(|key| key.unparse(kg_core::os(platform)))
                .map_err(|error| kg_domain::OpError::Invalid(error.to_string()))
        })
        .collect::<Result<Vec<_>>>()
        .map(|keys| keys.join(" "))
}

/// The plugin half of `kg keymap`: a command is `<plugin-id>:<command>`. Core checked the key.
pub(crate) async fn keymap(
    host: &Entity<PluginHost>,
    op: PluginKeymap,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let platform = KeyPlatform::host();
    if let PluginKeymap::Conflict { keys } = &op {
        let owner = host.read_with(cx, |host, _| {
            host.commands()
                .into_iter()
                .find(|command| {
                    command.key.as_deref().is_some_and(|key| {
                        kg_domain::overlaps(&crate::keys::text_sequence(key, platform), keys)
                    })
                })
                .map_or_else(String::new, |command| command.action())
        });
        return Ok(OpResult::Text(owner));
    }
    let (action, key) = match op {
        PluginKeymap::Get => {
            let keys: Map<String, Value> = host.read_with(cx, |host, _| {
                host.commands()
                    .into_iter()
                    .map(|command| {
                        (
                            command.action(),
                            command.key.map_or(Value::Null, Value::from),
                        )
                    })
                    .collect()
            });
            return Ok(OpResult::Setting(Value::Object(keys)));
        }
        PluginKeymap::Conflict { .. } => return Ok(OpResult::Text(String::new())),
        PluginKeymap::Set {
            action,
            reset: true,
            ..
        } => (action, Saved::Default),
        PluginKeymap::Set { action, key, .. } => (action, Saved::Key(key)),
        PluginKeymap::Remove { action } => (action, Saved::None),
    };
    let KeymapAction::Plugin { plugin, command } = KeymapAction::parse(&action)? else {
        return Err(kg_domain::OpError::Invalid(format!(
            "{action} is not <plugin-id>:<command>"
        )));
    };
    let bindings = host.update(cx, |host, cx| {
        let commands = host.commands();
        let active = host.active.get_mut(&plugin).ok_or_else(|| {
            kg_domain::OpError::NotFound(format!("plugin {plugin} is not enabled"))
        })?;
        if !active
            .manifest
            .commands
            .iter()
            .any(|item| item.id == command)
        {
            return Err(kg_domain::OpError::NotFound(format!(
                "plugin {plugin} has no command {command}"
            )));
        }
        match key {
            Saved::Default => {
                active.bindings.remove(&command);
            }
            Saved::None => {
                active.bindings.insert(command, None);
            }
            Saved::Key(key) => {
                // The window refuses a key that overlaps one of its own, so a plugin key may not either.
                let entered = crate::keys::text_sequence(&key, platform);
                let taken =
                    kg_domain::conflict(&crate::keys::window_keys(cx), &entered).or_else(|| {
                        commands
                            .iter()
                            .filter(|item| item.plugin != plugin || item.id != command)
                            .find(|item| {
                                item.key.as_deref().is_some_and(|other| {
                                    kg_domain::overlaps(
                                        &entered,
                                        &crate::keys::text_sequence(other, platform),
                                    )
                                })
                            })
                            .map(CommandContribution::action)
                    });
                if let Some(conflict) = taken {
                    return Ok(Err(conflict));
                }
                active.bindings.insert(command, Some(key));
            }
        }
        cx.notify();
        Ok(Ok(active.bindings.clone()))
    })?;
    match bindings {
        Ok(bindings) => {
            store_bindings(host, plugin, &bindings, cx).await?;
            Ok(OpResult::Setting(json!({ "ok": true })))
        }
        Err(conflict) => Err(kg_domain::OpError::Conflict(conflict)),
    }
}

enum Saved {
    Default,
    None,
    Key(String),
}

async fn store_bindings(
    host: &Entity<PluginHost>,
    plugin: PluginId,
    bindings: &BTreeMap<String, Option<String>>,
    cx: &mut AsyncApp,
) -> Result<()> {
    let permit = host
        .read_with(cx, |host, _| host.permit(&plugin))
        .ok_or_else(|| PluginHost::changed_while_saving(&plugin))?;
    let value = serde_json::to_value(bindings)?;
    let workspace = cx.update(|cx| Workspace::global(cx));
    workspace
        .read_with(cx, |workspace, _| {
            workspace.commit_plugin_config(plugin.clone(), BINDINGS.into(), value, None, permit)
        })
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests;
