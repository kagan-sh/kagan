#[derive(Default)]
pub(crate) struct Watchdog {
    pub(crate) slow: bool,
    pub(crate) error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginState {
    Ready,
    Outdated { reason: String },
}

#[derive(Clone)]
pub struct PluginStatus {
    pub id: kg_domain::PluginId,
    /// The name its manifest gives it.
    pub name: String,
    /// `None` when the plugin's manifest could not be read.
    pub version: Option<String>,
    pub source: String,
    /// What the person approved, one line each.
    pub powers: Vec<String>,
    /// Whether the person has it enabled.
    pub enabled: bool,
    pub state: PluginState,
    /// Whether it has been slow enough to warn about.
    pub slow: bool,
    /// Why it failed to load, when it did.
    pub error: Option<String>,
    /// What the person must know about it, when there is anything.
    pub note: Option<String>,
}
