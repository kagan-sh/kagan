use std::sync::Arc;

use gpui::{App, Global};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RemoteDevice {
    pub id: String,
    pub label: String,
    pub scope: String,
    pub fingerprint: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RemoteHostEntry {
    pub alias: String,
    pub host_id: String,
    pub endpoint: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RemoteStatus {
    pub enabled: bool,
    pub endpoint: Option<String>,
    pub pairing_uri: Option<String>,
    pub pairing_code: Option<String>,
    pub pending_device_id: Option<String>,
    pub pending_fingerprint: Option<String>,
    pub devices: Vec<RemoteDevice>,
    pub error: Option<String>,
    pub remote_hosts: Vec<RemoteHostEntry>,
    pub remote_pairing: Option<String>,
    pub remote_error: Option<String>,
}

pub trait RemoteControl: Send + Sync + 'static {
    fn status(&self) -> RemoteStatus;
    fn set_enabled(&self, enabled: bool) -> RemoteStatus;
    fn refresh_pairing(&self) -> RemoteStatus;
    fn confirm_pairing(&self) -> RemoteStatus;
    fn revoke_device(&self, device_id: &str) -> RemoteStatus;
    fn pair_remote(&self, uri: &str, alias: &str) -> RemoteStatus;
    fn remove_remote(&self, alias: &str) -> RemoteStatus;
    /// Opens a dedicated remote window for a saved host alias.
    ///
    /// # Errors
    ///
    /// Returns a message when the alias is missing or the window cannot open.
    fn connect_remote(&self, alias: &str) -> Result<(), String>;
}

struct RemoteControlGlobal(Arc<dyn RemoteControl>);

impl Global for RemoteControlGlobal {}

pub fn install_remote_control(cx: &mut App, control: Arc<dyn RemoteControl>) {
    cx.set_global(RemoteControlGlobal(control));
}

pub(crate) fn remote_control(cx: &App) -> Option<Arc<dyn RemoteControl>> {
    cx.try_global::<RemoteControlGlobal>()
        .map(|holder| Arc::clone(&holder.0))
}
