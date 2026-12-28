use std::path::PathBuf;

use serde::{Deserialize, Serialize};

pub const UI_UNAVAILABLE: &str = "the ui driver needs a kagan window";

pub const UI_PERSON_ONLY: &str = "person-only approvals cannot be answered with kg ui";

pub const UI_SCREENSHOT_UNAVAILABLE: &str = "ui screenshot is not available on this platform";

pub const UI_RESIZE_VISIBLE: &str = "ui resize needs an offscreen window";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UiBounds {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UiElement {
    pub id: String,
    pub path: Vec<String>,
    pub role: Option<String>,
    pub label: Option<String>,
    pub value: Option<String>,
    pub bounds: UiBounds,
    pub focused: Option<bool>,
    pub disabled: Option<bool>,
    pub selected: Option<bool>,
    pub visible: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UiSnapshot {
    pub window: u32,
    pub elements: Vec<UiElement>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum UiOp {
    Snapshot {
        window: u32,
    },
    Click {
        element_id: String,
        within: Option<String>,
        window: u32,
    },
    Fill {
        element_id: String,
        text: String,
        window: u32,
    },
    Type {
        text: String,
        window: u32,
    },
    Press {
        element_id: String,
        key: String,
        window: u32,
    },
    Select {
        element_id: String,
        option: String,
        window: u32,
    },
    Key {
        keystroke: String,
        window: u32,
    },
    Attach {
        path: PathBuf,
        window: u32,
    },
    Scroll {
        element_id: String,
        dy: f32,
        within: Option<String>,
        window: u32,
    },
    Drag {
        from: String,
        to: String,
        at: DropSide,
        within: Option<String>,
        hold: bool,
        window: u32,
    },
    Drop {
        window: u32,
    },
    Screenshot {
        path: PathBuf,
        window: u32,
    },
    Resize {
        width: u16,
        height: u16,
        window: u32,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DropSide {
    Top,
    #[default]
    Middle,
    Bottom,
}

impl DropSide {
    #[must_use]
    pub fn fraction(self) -> f32 {
        match self {
            Self::Top => 0.125,
            Self::Middle => 0.5,
            Self::Bottom => 0.875,
        }
    }
}
