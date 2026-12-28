use kg_domain::PluginId;

#[derive(Clone, Debug, PartialEq, gpui::Action)]
#[action(no_json)]
pub(crate) struct RunCommand {
    plugin: PluginId,
    command: String,
}

impl RunCommand {
    #[must_use]
    pub(crate) fn new(plugin: PluginId, command: String) -> Self {
        Self { plugin, command }
    }

    #[cfg(feature = "desktop")]
    #[must_use]
    pub(crate) fn plugin(&self) -> &PluginId {
        &self.plugin
    }

    #[cfg(feature = "desktop")]
    #[must_use]
    pub(crate) fn command(&self) -> &str {
        &self.command
    }
}
