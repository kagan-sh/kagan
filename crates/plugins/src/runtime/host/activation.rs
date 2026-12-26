use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use kg_core::WorkspaceHandle;
use kg_domain::{OpError, PluginId};
use serde_json::{Map, Value};

use crate::manifest::{self, AgentChoice, Grant, Setting};
use crate::{Discovered, Level, Result, command, discover, runtime::blocking, schedule};

use super::{Active, Hold, PluginHostHandle, hold, load_status};

pub(crate) async fn activate(
    host: &PluginHostHandle,
    record: &kg_domain::Plugin,
    discovered: Option<Discovered>,
    cx: &PluginHostHandle,
) -> Result<()> {
    if host.read_with(cx, |host, _| host.safe_mode()) {
        return Ok(());
    }
    let discovered = if let Some(discovered) = discovered {
        discovered
    } else {
        let root = record.root.clone();
        let data_dir = host.read_with(cx, |host, _| host.data_dir.clone());
        blocking(cx, move || discover(&root, &data_dir)).await?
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
        host.update(&mut (), |host, cx| {
            host.unload(&id, cx);
            host.active.remove(&id);
            host.warnings.remove(&id);
            host.outdated.insert(id, reason);
            cx.notify();
        });
        return Ok(());
    }
    let approved = crate::manifest::approved(record)?;
    let asked = Grant::of(&discovered.manifest);
    if !asked.within(&approved) {
        host.update(&mut (), |host, cx| {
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
    let paused = host.update(&mut (), |host, _| host.pause_activation(&record.id));
    let workspace = host.read_with(cx, |host, _| host.workspace.clone());
    grant.keep_paths(&stored_grant(&record.id, &workspace).await?);
    let (settings, agents) =
        stored_settings(&record.id, &discovered.manifest.settings, &workspace).await?;
    load_secrets(host, &record.id, discovered.manifest.settings.secrets(), cx).await;
    let bindings = stored_bindings(&record.id, &workspace).await?;
    if host.read_with(cx, |host, _| host.safe_mode()) {
        return Ok(());
    }
    host.update(&mut (), |host, cx| {
        host.unload(&record.id, cx);
        let generation = host.active.get(&record.id).map_or(0, |a| a.generation);
        host.begin_activation(&record.id);
        host.warnings.remove(&record.id);
        host.outdated.remove(&record.id);
        let manifest = &discovered.manifest;
        let identity = (manifest.name.clone(), manifest.version.clone());
        host.identities.insert(record.id.clone(), identity);
        let schedules = schedule::start(cx.handle(), &record.id, &manifest.schedules);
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
                settings: Arc::new(Mutex::new(settings)),
                agents: Arc::new(Mutex::new(agents)),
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

pub(crate) async fn start(
    host: &PluginHostHandle,
    record: &kg_domain::Plugin,
    discovered: Option<Discovered>,
    cx: &PluginHostHandle,
) -> Result<()> {
    let started = activate(host, record, discovered, cx).await;
    if let Err(error) = &started {
        let (id, reason) = (record.id.clone(), error.to_string());
        host.update(&mut (), |host, _| {
            host.warnings.insert(id, reason);
        });
    }
    if started.is_ok() {
        host.update(&mut (), |host, _| host.clear_runtime_failure(&record.id));
        load_status(host, &record.id, cx).await;
    }
    started
}

async fn stored_grant(id: &PluginId, workspace: &WorkspaceHandle) -> Result<Grant> {
    let id = id.clone();
    let plugins = workspace.read(|workspace, _| workspace.plugins())?.await?;
    let Some(plugin) = plugins.into_iter().find(|plugin| plugin.id == id) else {
        return Ok(Grant::default());
    };
    Ok(serde_json::from_value(plugin.approved).unwrap_or_default())
}

async fn stored_bindings(
    id: &PluginId,
    workspace: &WorkspaceHandle,
) -> Result<BTreeMap<String, Option<String>>> {
    plugin_setting(id, workspace, command::BINDINGS)
        .await?
        .map(serde_json::from_value)
        .transpose()
        .map_err(|error| OpError::Failed(error.to_string()))
        .map(Option::unwrap_or_default)
}

// The stored settings, with the agent picks kept apart from them.
async fn stored_settings(
    id: &PluginId,
    declared: &manifest::Settings,
    workspace: &WorkspaceHandle,
) -> Result<(Map<String, Value>, BTreeMap<String, Option<AgentChoice>>)> {
    let mut settings = Map::new();
    let mut agents = BTreeMap::new();
    for (key, setting) in declared.iter() {
        let stored = plugin_setting(id, workspace, key).await?;
        match setting {
            Setting::Provider { .. } => {
                let choice = stored.and_then(|value| serde_json::from_value(value).ok());
                agents.insert(key.clone(), choice);
            }
            Setting::Secret { .. } => {
                // A key that was a plain setting before keeps no copy of its value in the database.
                if stored.is_some_and(|value| !value.is_null()) {
                    workspace
                        .read(|workspace, _| {
                            workspace.set_plugin_value(id.clone(), key.clone(), Value::Null)
                        })?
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
    host: &PluginHostHandle,
    id: &PluginId,
    declared: Vec<String>,
    cx: &PluginHostHandle,
) {
    let store = host.read_with(cx, |host, _| host.secrets.clone());
    let id = id.clone();
    blocking(cx, move || {
        for problem in store.load(&id, &declared) {
            store.note(&id, Level::Warn, &problem);
        }
    })
    .await;
}

async fn plugin_setting(
    id: &PluginId,
    workspace: &WorkspaceHandle,
    key: &str,
) -> Result<Option<Value>> {
    workspace
        .read(|workspace, _| workspace.plugin_value(id.clone(), key.to_owned()))?
        .await
}
