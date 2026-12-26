use std::collections::BTreeMap;
use std::path::PathBuf;

use kg_domain::{OpError, PluginId};
use serde_json::Value;

use crate::index;
use crate::manifest::{Area, Grant, Setting};
use crate::{PluginState, PluginStatus, PluginTheme, SET};

use super::{HostCx, PluginHost, PluginHostHandle};
use crate::manifest::ViewGrant;

impl PluginHost {
    pub fn settings(&self, id: &PluginId) -> Vec<(String, Setting, Value)> {
        self.active.get(id).map_or_else(Vec::new, |active| {
            active
                .manifest
                .settings
                .iter()
                .map(|(key, schema)| {
                    let value = self.value(id, key).unwrap_or(Value::Null);
                    (key.clone(), schema.clone(), value)
                })
                .collect()
        })
    }

    /// Said beside a secret setting when this system has no keychain, so secrets go to a file.
    #[must_use]
    pub fn secret_warning(&self) -> Option<String> {
        self.secrets.warning()
    }

    /// A setting's value as everyone but the plugin sees it: a secret is `"set"` or `null`.
    pub(crate) fn value(&self, id: &PluginId, key: &str) -> Option<Value> {
        let active = self.active.get(id)?;
        if let Some(Setting::Secret { .. }) = active.manifest.settings.get(key) {
            return Some(self.secrets.is_set(id, key).then_some(SET).into());
        }
        active.value(key)
    }

    /// Why a plugin is not running: a fault, a crash, or a start that failed.
    pub(crate) fn failure(&self, id: &PluginId) -> Option<String> {
        self.active
            .get(id)
            .and_then(|active| {
                active.fault.clone().or_else(|| {
                    active
                        .loaded
                        .as_ref()
                        .and_then(|loaded| loaded.sidecar.failure())
                })
            })
            .or_else(|| self.warnings.get(id).cloned())
            .map(|failure| self.secrets.redact(id, &failure))
    }

    pub(crate) fn kept(&self, id: &PluginId) -> Option<String> {
        self.active
            .get(id)
            .and_then(|active| active.loaded.as_ref())
            .and_then(|loaded| loaded.sidecar.kept())
    }

    pub(crate) fn row_note(
        &self,
        id: &PluginId,
        tool_notes: &BTreeMap<PluginId, String>,
    ) -> Option<String> {
        let note = tool_notes.get(id).cloned();
        let kept = self.kept(id);
        match (note, kept) {
            (Some(note), Some(kept)) => Some(format!("{note} · {kept}")),
            (Some(note), None) => Some(note),
            (None, Some(kept)) => Some(kept),
            (None, None) => None,
        }
    }

    /// Index locations without passwords.
    ///
    /// # Errors
    /// When the saved list cannot be read; the text says why.
    pub fn indexes(&self) -> std::result::Result<Vec<String>, OpError> {
        self.indexes
            .as_ref()
            .map(|saved| saved.iter().map(|known| index::shown(known)).collect())
            .map_err(|error| OpError::Failed(error.to_string()))
    }

    #[must_use]
    pub fn allows_open_url(&self, id: &PluginId) -> bool {
        self.active
            .get(id)
            .is_some_and(|active| active.grant.powers.open_url)
    }

    #[must_use]
    pub fn allows_threads(&self, id: &PluginId) -> bool {
        self.active
            .get(id)
            .is_some_and(|active| active.grant.powers.areas.contains(&Area::Threads))
    }

    #[must_use]
    pub fn allows_chat(&self, id: &PluginId) -> bool {
        self.active.get(id).is_some_and(|active| {
            active
                .grant
                .powers
                .areas
                .contains(&crate::manifest::Area::Chat)
        })
    }

    #[must_use]
    pub fn installing(&self) -> Option<String> {
        kg_process::lock(&self.installing).clone()
    }

    /// Stops the install that runs now, so its git steps end. Returns false when none runs.
    #[must_use]
    pub(crate) fn stop_install(&self) -> bool {
        kg_process::lock(&self.install_stop).take().is_some()
    }

    /// Whether a git install is downloading now, so Cancel applies.
    #[must_use]
    pub fn stoppable(&self) -> bool {
        kg_process::lock(&self.install_stop).is_some()
    }

    #[must_use]
    pub fn status(&self) -> Vec<PluginStatus> {
        let tool_notes = self.tool_notes();
        self.records
            .iter()
            .map(|(id, record)| {
                let approved = crate::manifest::approved(record).unwrap_or_else(|error| {
                    kg_core::log::error(format_args!("{error}"));
                    Grant::default()
                });
                let state = self.outdated.get(id).map_or(PluginState::Ready, |reason| {
                    PluginState::Outdated {
                        reason: reason.clone(),
                    }
                });
                PluginStatus {
                    id: id.clone(),
                    name: self
                        .identities
                        .get(id)
                        .map_or_else(|| id.0.clone(), |(name, _)| name.clone()),
                    version: self.identities.get(id).map(|(_, version)| version.clone()),
                    source: crate::index::shown(&record.source),
                    powers: approved.lines(),
                    enabled: record.enabled,
                    state,
                    error: self.failure(id),
                    note: tool_notes.get(id).cloned(),
                    kept: self.kept(id),
                }
            })
            .collect()
    }

    /// Tool names are global to an agent, so a name two plugins declare reaches it once. The note
    /// names the later plugin and the one that owns the name.
    pub(crate) fn tool_notes(&self) -> BTreeMap<PluginId, String> {
        let mut owners: BTreeMap<&str, &PluginId> = BTreeMap::new();
        let mut notes = BTreeMap::new();
        for (id, active) in &self.active {
            for tool in &active.manifest.tools {
                match owners.get(tool.name.as_str()) {
                    Some(owner) if *owner != id => {
                        notes.insert(
                            id.clone(),
                            format!(
                                "tool {} is also declared by plugin {owner}; the agent sees one",
                                tool.name
                            ),
                        );
                    }
                    Some(_) => {}
                    None => {
                        owners.insert(&tool.name, id);
                    }
                }
            }
        }
        notes
    }

    /// The themes of enabled plugins.
    pub fn themes(&self) -> impl Iterator<Item = PluginTheme<'_>> {
        self.active.values().flat_map(|active| {
            active.themes.iter().map(|(id, file)| PluginTheme {
                id,
                plugin: &active.manifest.name,
                file,
            })
        })
    }

    /// Returns the installed plugin's icon, if it has a readable icon file.
    #[must_use]
    pub fn icon(&self, id: &PluginId) -> Option<&[u8]> {
        self.active
            .get(id)
            .map(|active| active.icon.as_slice())
            .filter(|icon| !icon.is_empty())
    }

    #[must_use]
    pub fn asset_icon(&self, id: &PluginId, rel: &str) -> Option<&[u8]> {
        self.active
            .get(id)
            .and_then(|active| active.icons.get(rel))
            .map(Vec::as_slice)
    }

    #[must_use]
    pub fn panel_icon(&self, id: &PluginId, panel: &str) -> Option<&str> {
        self.active
            .get(id)?
            .manifest
            .ui
            .panels
            .iter()
            .find(|item| item.id == panel)?
            .icon
            .as_deref()
    }
}
impl PluginHost {
    pub(crate) fn is_live(&self, id: &PluginId, generation: u64) -> bool {
        self.active.get(id).is_some_and(|active| {
            active.generation == generation
                && (active.loaded.is_some()
                    || active
                        .loading
                        .as_ref()
                        .is_some_and(|loading| loading.generation == generation))
        })
    }

    #[must_use]
    pub fn generation(&self, id: &PluginId) -> Option<u64> {
        self.active
            .get(id)
            .filter(|active| active.loaded.is_some())
            .map(|active| active.generation)
    }

    #[must_use]
    pub fn load_generation(&self, id: &PluginId) -> Option<u64> {
        self.active.get(id).map(|active| active.generation)
    }

    /// Whether every enabled plugin found at launch has had its start.
    #[must_use]
    pub fn started(&self) -> bool {
        self.started
    }

    #[cfg(test)]
    #[must_use]
    pub fn is_loaded(&self, id: &PluginId) -> bool {
        self.active
            .get(id)
            .is_some_and(|active| active.loaded.is_some())
    }
}
impl PluginHost {
    fn runtime_failure_file(&self, id: &PluginId) -> PathBuf {
        kg_core::plugin_dir(&self.data_dir, id).join("runtime-failed")
    }

    pub(crate) fn runtime_failure(&self, id: &PluginId) -> Option<String> {
        std::fs::read_to_string(self.runtime_failure_file(id))
            .ok()
            .map(|reason| reason.trim().to_owned())
            .filter(|reason| !reason.is_empty())
    }

    fn record_runtime_failure(&self, id: &PluginId, message: &str) {
        let path = self.runtime_failure_file(id);
        if let Some(parent) = path.parent()
            && let Err(error) = kg_core::private_data_folder(parent)
        {
            kg_core::log::error(format_args!("plugin failure marker: {error}"));
            return;
        }
        if let Err(error) = std::fs::write(&path, message) {
            kg_core::log::error(format_args!("plugin failure marker: {error}"));
        }
    }

    pub(crate) fn clear_runtime_failure(&self, id: &PluginId) {
        let path = self.runtime_failure_file(id);
        if let Err(error) = std::fs::remove_file(path)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            kg_core::log::error(format_args!("plugin failure marker: {error}"));
        }
    }

    pub(crate) fn runtime_failed(
        &mut self,
        id: &PluginId,
        generation: u64,
        message: &str,
        kind: Option<kg_script::ScriptErrorKind>,
        cx: &mut HostCx,
    ) {
        if !self.is_live(id, generation) {
            return;
        }
        let message = self.secrets.redact(id, message);
        let changed = self.active.get_mut(id).is_some_and(|active| {
            if active.fault.as_deref() == Some(message.as_str()) && active.fault_kind == kind {
                return false;
            }
            active.fault = Some(message.clone());
            active.fault_kind = kind;
            true
        });
        if !changed {
            return;
        }
        self.record_runtime_failure(id, &message);
        self.unload(id, cx);
        self.secrets
            .note_later(id, crate::Level::Warn, &message, &cx.runtime());
        cx.notify();
    }
}
impl PluginHost {
    #[must_use]
    pub fn plugin_data(&self, id: &PluginId) -> PathBuf {
        kg_core::plugin_data_dir(&self.data_dir, id)
    }

    /// The plugin folder, for serving that plugin's own page.
    #[must_use]
    pub fn plugin_root(&self, id: &PluginId) -> Option<PathBuf> {
        self.active.get(id).map(|active| active.root.clone())
    }

    /// Grants this plugin's `powers.fetch` names.
    #[must_use]
    pub fn fetch_hosts(&self, id: &PluginId) -> Vec<ViewGrant> {
        self.active.get(id).map_or_default(|active| {
            active
                .grant
                .powers
                .fetch
                .iter()
                .filter_map(|fetch| fetch.view_grant().ok())
                .collect()
        })
    }
}

pub(crate) async fn load_status(host: &PluginHostHandle, id: &PluginId, cx: &PluginHostHandle) {
    if host
        .read_with(cx, |host, _| host.runtime_failure(id))
        .is_some()
    {
        return;
    }
    let declared = host.read_with(cx, |host, _| {
        host.active
            .get(id)
            .is_some_and(|active| active.manifest.ui.status.is_some())
    });
    if !declared {
        return;
    }
    let load = host.update(&mut (), |host, cx| host.load(id, cx));
    if let Err(error) = load.await {
        let message = error.to_string();
        let runtime = host.runtime();
        host.update(&mut (), |host, _| {
            host.secrets
                .note_later(id, crate::Level::Warn, &message, &runtime);
        });
    }
}
