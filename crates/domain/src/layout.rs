use std::path::Path;

use serde::{Deserialize, Deserializer, Serialize};

use crate::{PluginId, Slot, SlotChoice, prefs};

pub const MAX_LAYOUT_BYTES: u64 = 64 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LayoutDensity {
    Compact,
    #[default]
    Comfortable,
    Spacious,
}

impl LayoutDensity {
    #[must_use]
    pub const fn preference(self) -> &'static str {
        match self {
            Self::Compact => "compact",
            Self::Comfortable => "default",
            Self::Spacious => "roomy",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct SidebarLayout {
    pub default_open: bool,
    pub width: f32,
    pub compact_rows: bool,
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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct DrawerLayout {
    pub default_open: bool,
    pub width: f32,
}

impl Default for DrawerLayout {
    fn default() -> Self {
        Self {
            default_open: false,
            width: 280.,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct ActivityStripLayout {
    pub visible: bool,
    pub plugin_status: bool,
}

impl Default for ActivityStripLayout {
    fn default() -> Self {
        Self {
            visible: true,
            plugin_status: true,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct LayoutSlots {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub threads: Option<SlotChoice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<SlotChoice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat: Option<SlotChoice>,
}

impl LayoutSlots {
    #[must_use]
    pub fn get(&self, slot: Slot) -> Option<&SlotChoice> {
        match slot {
            Slot::Threads => self.threads.as_ref(),
            Slot::Review => self.review.as_ref(),
            Slot::Chat => self.chat.as_ref(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LayoutPreset {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub sidebar: SidebarLayout,
    pub drawer: DrawerLayout,
    pub activity_strip: ActivityStripLayout,
    pub density: LayoutDensity,
    pub slots: LayoutSlots,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawPreset {
    #[serde(default)]
    name: Option<String>,
    #[serde(default = "default_sidebar")]
    sidebar: SidebarLayout,
    #[serde(default = "default_drawer")]
    drawer: DrawerLayout,
    #[serde(default = "default_activity_strip")]
    activity_strip: ActivityStripLayout,
    #[serde(default)]
    density: LayoutDensity,
    #[serde(default)]
    slots: LayoutSlots,
}

fn default_sidebar() -> SidebarLayout {
    SidebarLayout::default()
}

fn default_drawer() -> DrawerLayout {
    DrawerLayout::default()
}

fn default_activity_strip() -> ActivityStripLayout {
    ActivityStripLayout::default()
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
            slots: raw.slots,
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
pub enum LayoutPresetError {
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
    pub fn display_name(&self, id: &str) -> String {
        self.name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .unwrap_or(id)
            .to_owned()
    }

    #[must_use]
    pub fn slot_choice(&self, slot: Slot, offered: impl FnOnce(&PluginId) -> bool) -> SlotChoice {
        match self.slots.get(slot) {
            Some(SlotChoice::Plugin(id)) if offered(id) => SlotChoice::Plugin(id.clone()),
            _ => SlotChoice::Kagan,
        }
    }

    /// Reads a layout preset from a path.
    ///
    /// # Errors
    /// When the path is not a regular file, is too big, or is not a layout preset.
    pub fn read(path: &Path) -> Result<Self, LayoutPresetError> {
        let meta = std::fs::metadata(path)?;
        if !meta.is_file() {
            return Err(LayoutPresetError::NotAFile);
        }
        if meta.len() > MAX_LAYOUT_BYTES {
            return Err(LayoutPresetError::TooBig);
        }
        let bytes = std::fs::read(path)?;
        if bytes.len() as u64 > MAX_LAYOUT_BYTES {
            return Err(LayoutPresetError::TooBig);
        }
        Self::parse(&bytes)
    }

    /// Parses a layout preset from bytes.
    ///
    /// # Errors
    /// When the bytes are not JSON, hold an unknown field, or hold an invalid value.
    pub fn parse(bytes: &[u8]) -> Result<Self, LayoutPresetError> {
        Ok(serde_json::from_slice(bytes)?)
    }
}

#[cfg(test)]
#[path = "layout_test.rs"]
mod tests;
