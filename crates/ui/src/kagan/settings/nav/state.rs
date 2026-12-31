use kg_domain::PluginId;

#[derive(Clone, PartialEq, Eq, Default)]
pub(in crate::kagan::settings) enum Category {
    #[default]
    General,
    Remote,
    Appearance,
    Keyboard,
    Installed,
    Updates,
    Plugin(PluginId),
}
