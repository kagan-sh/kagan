use clap::Subcommand;
use serde::{Deserialize, Serialize};

use crate::PluginId;
use crate::op::browser::PageAction;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SurfacePlacement {
    Left,
    Right,
    Center,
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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Subcommand)]
#[serde(rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum SurfaceOp {
    /// Declared plugin surfaces, and which are on screen
    List,
    /// Show the threads list in the left sidebar
    Threads,
    /// Show a declared surface. Succeeds only when it is on screen.
    Open { plugin: PluginId, id: String },
    /// Close a left tool, a center page, or a right tab
    Close { plugin: PluginId, id: String },
    /// Controls and text on a web panel's page, each control with a ref for the next command
    Snapshot { plugin: PluginId, id: String },
    /// Click the control with this ref
    Click {
        plugin: PluginId,
        id: String,
        #[arg(value_name = "ref")]
        #[serde(rename = "ref")]
        ref_id: u32,
    },
    /// Set a control's text
    Fill {
        plugin: PluginId,
        id: String,
        #[arg(value_name = "ref")]
        #[serde(rename = "ref")]
        ref_id: u32,
        text: String,
    },
    /// Insert text into the focused control
    Type {
        plugin: PluginId,
        id: String,
        text: String,
    },
    /// Press enter, escape, tab, a letter, or an arrow
    Press {
        plugin: PluginId,
        id: String,
        key: String,
    },
    /// Choose a <select> option by value or label
    Select {
        plugin: PluginId,
        id: String,
        #[arg(value_name = "ref")]
        #[serde(rename = "ref")]
        ref_id: u32,
        option: String,
    },
    /// Scroll the page by dy pixels
    Scroll {
        plugin: PluginId,
        id: String,
        #[arg(allow_hyphen_values = true)]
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
            Self::Snapshot { plugin, id }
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
