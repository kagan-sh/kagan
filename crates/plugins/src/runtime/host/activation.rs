use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::Path;
use std::rc::Rc;

use gpui::{AppContext as _, AsyncApp, Entity};
use kg_core::Workspace;
use kg_domain::{OpError, PluginId};
use serde_json::{Map, Value};

use crate::manifest::{self, AgentChoice, Grant, Setting};
use crate::{Level, Result, commands, schedule};

use super::{Active, Discovered, Hold, PluginHost, Schema, hold};

pub(crate) fn discover(root: &Path, data_dir: &Path) -> Result<Discovered> {
    let manifest = manifest::read(root, data_dir)?;
    let icon = manifest
        .icon
        .as_ref()
        .and_then(|path| {
            let root = dunce::canonicalize(root).ok()?;
            let path = dunce::canonicalize(root.join(path)).ok()?;
            path.starts_with(&root)
                .then_some(path)
                .and_then(|path| std::fs::read(path).ok())
        })
        .unwrap_or_default();
    let icons = crate::icon::assets(root, &manifest).map_err(|error| {
        OpError::Invalid(format!("{} in {}: {error}", manifest::FILE, root.display()))
    })?;
    let schemas = manifest
        .tools
        .iter()
        .map(|tool| {
            let invalid = |message: String| {
                OpError::Invalid(format!(
                    "plugin {} tool {} input {}: {message}",
                    manifest.id,
                    tool.name,
                    tool.input.display()
                ))
            };
            let text = std::fs::read_to_string(root.join(&tool.input))
                .map_err(|error| invalid(error.to_string()))?;
            let value: Value =
                serde_json::from_str(&text).map_err(|error| invalid(error.to_string()))?;
            if value["type"] != "object" {
                return Err(invalid("the schema must have type object".into()));
            }
            let validator = crate::schema::Validator::compile(&value).map_err(invalid)?;
            Ok(Schema { value, validator })
        })
        .collect::<Result<_>>()?;
    let themes = manifest.themes(root).map_err(|message| {
        OpError::Invalid(format!(
            "{} in {}: {message}",
            manifest::FILE,
            root.display()
        ))
    })?;
    Ok(Discovered {
        manifest,
        schemas,
        icon,
        icons,
        themes,
    })
}

pub(crate) async fn activate(
    host: &Entity<PluginHost>,
    record: &kg_domain::Plugin,
    discovered: Option<Discovered>,
    cx: &mut AsyncApp,
) -> Result<()> {
    if host.read_with(cx, |host, _| host.safe_mode()) {
        return Ok(());
    }
    let discovered = if let Some(discovered) = discovered {
        discovered
    } else {
        let root = record.root.clone();
        let data_dir = host.read_with(cx, |host, _| host.data_dir.clone());
        cx.background_spawn(async move { discover(&root, &data_dir) })
            .await?
    };
    if discovered.manifest.id != record.id {
        return Err(OpError::Invalid(format!(
            "{} holds plugin {}, not {}",
            record.root.display(),
            discovered.manifest.id,
            record.id
        )));
    }
    if let Some(reason) = discovered.manifest.outdated() {
        let id = record.id.clone();
        host.update(cx, |host, cx| {
            host.unload(&id, cx);
            host.active.remove(&id);
            host.warnings.remove(&id);
            host.outdated.insert(id, reason);
            cx.notify();
        });
        return Ok(());
    }
    let approved = crate::ops::approved(record)?;
    let asked = Grant::of(&discovered.manifest);
    if !asked.within(&approved) {
        host.update(cx, |host, cx| {
            host.end_activation(&record.id);
            host.unload(&record.id, cx);
            host.active.remove(&record.id);
        });
        return Err(OpError::Invalid(format!(
            "plugin {id} needs approval for: {}; run `kg plugin update {id}` from a thread",
            asked.added(&approved).join(", "),
            id = record.id
        )));
    }
    let mut grant = approved.intersect(&asked);
    let paused = host.update(cx, |host, _| host.pause_activation(&record.id));
    let workspace = cx.update(|cx| Workspace::global(cx));
    grant.keep_paths(&stored_grant(&record.id, &workspace, cx).await?);
    let declared = &discovered.manifest.settings;
    let (settings, agents) = stored_settings(&record.id, declared, &workspace, cx).await?;
    load_secrets(host, &record.id, discovered.manifest.settings.secrets(), cx).await;
    let bindings = plugin_setting(&record.id, &workspace, commands::BINDINGS, cx).await?;
    let bindings = bindings
        .map(serde_json::from_value)
        .transpose()
        .map_err(|error| OpError::Failed(error.to_string()))?
        .unwrap_or_default();
    if host.read_with(cx, |host, _| host.safe_mode()) {
        return Ok(());
    }
    host.update(cx, |host, cx| {
        host.unload(&record.id, cx);
        let generation = host
            .active
            .get(&record.id)
            .map_or(0, |active| active.generation);
        host.begin_activation(&record.id);
        host.warnings.remove(&record.id);
        host.outdated.remove(&record.id);
        let manifest = &discovered.manifest;
        let identity = (manifest.name.clone(), manifest.version.clone());
        host.identities.insert(record.id.clone(), identity);
        let schedules = schedule::start(&record.id, &manifest.schedules, cx);
        host.active.insert(
            record.id.clone(),
            Active {
                root: record.root.clone(),
                manifest: discovered.manifest,
                icon: discovered.icon,
                icons: discovered.icons,
                themes: discovered.themes,
                grant,
                schemas: discovered.schemas,
                settings: Rc::new(RefCell::new(settings)),
                agents: Rc::new(RefCell::new(agents)),
                bindings,
                fault: None,
                fault_kind: None,
                loaded: None,
                loading: None,
                generation,
                _schedules: schedules,
            },
        );
        cx.notify();
    });
    paused.commit();
    hold(host, Hold::Activation, cx).await;
    Ok(())
}

async fn stored_grant(
    id: &PluginId,
    workspace: &Entity<Workspace>,
    cx: &mut AsyncApp,
) -> Result<Grant> {
    let id = id.clone();
    let plugins = workspace
        .read_with(cx, |workspace, _| workspace.plugins())
        .await?;
    let Some(plugin) = plugins.into_iter().find(|plugin| plugin.id == id) else {
        return Ok(Grant::default());
    };
    Ok(serde_json::from_value(plugin.approved).unwrap_or_default())
}

// The stored settings, with the agent picks kept apart from them.
async fn stored_settings(
    id: &PluginId,
    declared: &manifest::Settings,
    workspace: &Entity<Workspace>,
    cx: &mut AsyncApp,
) -> Result<(Map<String, Value>, BTreeMap<String, Option<AgentChoice>>)> {
    let mut settings = Map::new();
    let mut agents = BTreeMap::new();
    for (key, setting) in declared.iter() {
        let stored = plugin_setting(id, workspace, key, cx).await?;
        match setting {
            Setting::Provider { .. } => {
                let choice = stored.and_then(|value| serde_json::from_value(value).ok());
                agents.insert(key.clone(), choice);
            }
            Setting::Secret { .. } => {
                // A key that was a plain setting before keeps no copy of its value in the database.
                if stored.is_some_and(|value| !value.is_null()) {
                    workspace
                        .read_with(cx, |workspace, _| {
                            workspace.set_plugin_value(id.clone(), key.clone(), Value::Null)
                        })
                        .await?;
                }
                settings.insert(key.clone(), Value::Null);
            }
            Setting::Project { .. } => {
                let value = stored
                    .filter(|value| value.is_null() || value.is_string())
                    .unwrap_or_else(|| setting.default_value());
                settings.insert(key.clone(), value);
            }
            Setting::Number { .. } => {
                let value = stored
                    .and_then(number_value)
                    .unwrap_or_else(|| setting.default_value());
                settings.insert(key.clone(), value);
            }
            Setting::String { .. }
            | Setting::Boolean { .. }
            | Setting::Select { .. }
            | Setting::Folder { .. } => {
                let value = stored.unwrap_or_else(|| setting.default_value());
                settings.insert(key.clone(), value);
            }
        }
    }
    Ok((settings, agents))
}

fn number_value(value: Value) -> Option<Value> {
    match value {
        Value::Number(number) if number.as_f64().is_some_and(f64::is_finite) => {
            Some(Value::Number(number))
        }
        Value::String(text) => match serde_json::from_str::<Value>(text.trim()) {
            Ok(Value::Number(number)) if number.as_f64().is_some_and(f64::is_finite) => {
                Some(Value::Number(number))
            }
            _ => None,
        },
        _ => None,
    }
}

// A secret the keychain will not give is left unset and named in the plugin log.
async fn load_secrets(
    host: &Entity<PluginHost>,
    id: &PluginId,
    declared: Vec<String>,
    cx: &mut AsyncApp,
) {
    let store = host.read_with(cx, |host, _| host.secrets.clone());
    let id = id.clone();
    cx.background_spawn(async move {
        for problem in store.load(&id, &declared) {
            store.note(&id, Level::Warn, &problem);
        }
    })
    .await;
}

async fn plugin_setting(
    id: &PluginId,
    workspace: &Entity<Workspace>,
    key: &str,
    cx: &mut AsyncApp,
) -> Result<Option<Value>> {
    workspace
        .read_with(cx, |workspace, _| {
            workspace.plugin_value(id.clone(), key.to_owned())
        })
        .await
}
