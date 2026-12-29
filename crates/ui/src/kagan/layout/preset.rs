use serde::{Deserialize, Deserializer, Serialize};

use kg_domain::prefs;

pub(crate) const MAX_LAYOUT_BYTES: u64 = 64 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum LayoutDensity {
    Compact,
    #[default]
    Comfortable,
    Spacious,
}

impl LayoutDensity {
    #[must_use]
    pub(crate) const fn preference(self) -> &'static str {
        match self {
            Self::Compact => "compact",
            Self::Comfortable => "default",
            Self::Spacious => "roomy",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub(crate) struct SidebarLayout {
    pub(crate) default_open: bool,
    pub(crate) width: f32,
    pub(crate) compact_rows: bool,
}

impl Default for SidebarLayout {
    fn default() -> Self {
        Self {
            default_open: true,
            width: 256.,
            compact_rows: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub(crate) struct DrawerLayout {
    pub(crate) default_open: bool,
    pub(crate) width: f32,
}

impl Default for DrawerLayout {
    fn default() -> Self {
        Self {
            default_open: false,
            width: 280.,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub(crate) struct ActivityStripLayout {
    pub(crate) visible: bool,
    pub(crate) plugin_status: bool,
}

impl Default for ActivityStripLayout {
    fn default() -> Self {
        Self {
            visible: true,
            plugin_status: true,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LayoutPreset {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) name: Option<String>,
    pub(crate) sidebar: SidebarLayout,
    pub(crate) drawer: DrawerLayout,
    pub(crate) activity_strip: ActivityStripLayout,
    pub(crate) density: LayoutDensity,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawPreset {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    sidebar: SidebarLayout,
    #[serde(default)]
    drawer: DrawerLayout,
    #[serde(default)]
    activity_strip: ActivityStripLayout,
    #[serde(default)]
    density: LayoutDensity,
}

impl<'de> Deserialize<'de> for LayoutPreset {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        RawPreset::deserialize(deserializer).map(|raw| Self {
            name: raw.name,
            sidebar: SidebarLayout {
                width: clamp_width(raw.sidebar.width, prefs::LEFT_WIDTH_RANGE),
                ..raw.sidebar
            },
            drawer: DrawerLayout {
                width: clamp_width(raw.drawer.width, prefs::RIGHT_WIDTH_RANGE),
                ..raw.drawer
            },
            activity_strip: raw.activity_strip,
            density: raw.density,
        })
    }
}

fn clamp_width(value: f32, (min, max): (f32, f32)) -> f32 {
    if value.is_nan() || value < min {
        min
    } else if value > max {
        max
    } else {
        value
    }
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum LayoutPresetError {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("not a regular file")]
    NotAFile,
    #[error("larger than {} KiB", MAX_LAYOUT_BYTES / 1024)]
    TooBig,
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

impl LayoutPreset {
    #[must_use]
    pub(crate) fn display_name(&self, id: &str) -> String {
        self.name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .unwrap_or(id)
            .to_owned()
    }

    /// Parses a layout preset from bytes.
    ///
    /// # Errors
    /// When the bytes are not JSON, hold an unknown field, or hold an invalid value.
    pub(crate) fn parse(bytes: &[u8]) -> Result<Self, LayoutPresetError> {
        Ok(serde_json::from_slice(bytes)?)
    }
}

#[cfg(test)]
#[path = "preset_test.rs"]
mod tests;
