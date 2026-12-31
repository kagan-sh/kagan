use std::sync::Arc;

use gpui::{App, Global};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PhoneHostStatus {
    pub enabled: bool,
    pub endpoint: Option<String>,
    pub pairing_uri: Option<String>,
    pub pairing_code: Option<String>,
    pub pending_device_id: Option<String>,
    pub pending_fingerprint: Option<String>,
    pub error: Option<String>,
}

pub trait PhoneHostControl: Send + Sync + 'static {
    fn status(&self) -> PhoneHostStatus;
    fn set_enabled(&self, enabled: bool) -> PhoneHostStatus;
    fn refresh_pairing(&self) -> PhoneHostStatus;
    fn confirm_pairing(&self) -> PhoneHostStatus;
}

struct PhoneHostGlobal(Arc<dyn PhoneHostControl>);

impl Global for PhoneHostGlobal {}

pub fn install_phone_host(cx: &mut App, control: Arc<dyn PhoneHostControl>) {
    cx.set_global(PhoneHostGlobal(control));
}

pub(crate) fn phone_host(cx: &App) -> Option<Arc<dyn PhoneHostControl>> {
    cx.try_global::<PhoneHostGlobal>()
        .map(|holder| Arc::clone(&holder.0))
}
