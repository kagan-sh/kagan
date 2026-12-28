use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Appearance {
    Light,
    Dark,
    #[default]
    System,
}

/// The theme a fresh setting names, and the one the window paints without a chosen theme.
pub const DEFAULT_THEME: &str = "night";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeSettings {
    pub theme: String,
    pub mode: Appearance,
}

impl Default for ThemeSettings {
    fn default() -> Self {
        Self {
            theme: DEFAULT_THEME.into(),
            mode: Appearance::System,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum ThemeOp {
    Get,
    Set { theme: String, mode: Appearance },
    New { id: String, from: Option<String> },
    Folder,
}

#[must_use]
pub fn valid_theme_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

/// A theme id, or a plugin's theme as `<plugin id>/<theme id>`.
#[must_use]
pub fn valid_theme_choice(id: &str) -> bool {
    match id.split_once('/') {
        Some((plugin, theme)) => valid_theme_id(theme) && crate::PluginId(plugin.into()).valid(),
        None => valid_theme_id(id),
    }
}
