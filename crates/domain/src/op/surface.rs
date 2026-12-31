use serde::{Deserialize, Serialize};

use crate::PluginId;
use crate::op::browser::PageAction;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SurfacePlacement {
    Left,
    Right,
    Center,
    Footer,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceItem {
    pub plugin: PluginId,
    pub id: String,
    pub title: String,
    pub placement: SurfacePlacement,
    /// Selected or expanded. A change still waiting keeps the previous selection.
    pub open: bool,
    /// The body is painted at a non-zero size. While a change waits, this stays with the
    /// frame from before that change, unless a newer mount replaced the body.
    pub visible: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum SurfaceOp {
    List,
    Threads,
    Open {
        plugin: PluginId,
        id: String,
    },
    Close {
        plugin: PluginId,
        id: String,
    },
    Snapshot {
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        diff: bool,
        plugin: PluginId,
        id: String,
    },
    Click {
        plugin: PluginId,
        id: String,
        #[serde(rename = "ref")]
        ref_id: u32,
    },
    Fill {
        plugin: PluginId,
        id: String,
        #[serde(rename = "ref")]
        ref_id: u32,
        text: String,
    },
    Type {
        plugin: PluginId,
        id: String,
        text: String,
    },
    Press {
        plugin: PluginId,
        id: String,
        key: String,
    },
    Select {
        plugin: PluginId,
        id: String,
        #[serde(rename = "ref")]
        ref_id: u32,
        option: String,
    },
    Scroll {
        plugin: PluginId,
        id: String,
        dy: f32,
    },
}

/// A surface command that drives one web panel: the panel, and what to do in it. An action that
/// is `None` reads the page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfaceAct<'a> {
    pub plugin: &'a PluginId,
    pub id: &'a str,
    pub action: Option<PageAction<'a>>,
}

impl SurfaceOp {
    /// The panel and page work this command drives, or `None` for a command that only opens,
    /// closes or lists surfaces.
    #[must_use]
    pub fn act(&self) -> Option<SurfaceAct<'_>> {
        let (plugin, id) = match self {
            Self::Snapshot { plugin, id, .. }
            | Self::Click { plugin, id, .. }
            | Self::Fill { plugin, id, .. }
            | Self::Type { plugin, id, .. }
            | Self::Press { plugin, id, .. }
            | Self::Select { plugin, id, .. }
            | Self::Scroll { plugin, id, .. } => (plugin, id),
            Self::List | Self::Threads | Self::Open { .. } | Self::Close { .. } => return None,
        };
        Some(SurfaceAct {
            plugin,
            id,
            action: self.action(),
        })
    }

    fn action(&self) -> Option<PageAction<'_>> {
        Some(match self {
            Self::Click { ref_id, .. } => PageAction::Click { ref_id: *ref_id },
            Self::Fill { ref_id, text, .. } => PageAction::Fill {
                ref_id: *ref_id,
                text,
            },
            Self::Type { text, .. } => PageAction::Type { text },
            Self::Press { key, .. } => PageAction::Press { key },
            Self::Select { ref_id, option, .. } => PageAction::Select {
                ref_id: *ref_id,
                option,
            },
            Self::Scroll { dy, .. } => PageAction::Scroll { dy: *dy },
            Self::List
            | Self::Threads
            | Self::Open { .. }
            | Self::Close { .. }
            | Self::Snapshot { .. } => {
                return None;
            }
        })
    }
}
