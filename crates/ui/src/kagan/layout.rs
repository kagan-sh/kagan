use std::future::Future;

use gpui::{App, Pixels, px};
use kg_domain::{Op, OpError, OpResult, PreferenceOp};
use serde::{Serialize, de::DeserializeOwned};

use crate::HostClient;

const WINDOW: &str = "main";

pub(super) const LEFT_RANGE: (f32, f32) = kg_domain::prefs::LEFT_WIDTH_RANGE;
pub(super) use crate::design::geometry::shell::{
    CENTER_MIN, CENTER_PANEL_MIN, LEFT_DEFAULT, RAIL_WIDTH,
};

pub(super) const RIGHT_OVERLAY: &str = "RightOverlay";
pub(super) const LEFT_OVERLAY: &str = "LeftOverlay";

pub(super) fn clamp_width(width: Pixels, range: (f32, f32)) -> Pixels {
    px(f32::from(width).clamp(range.0, range.1))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Layout {
    pub(super) left_open: bool,
    pub(super) left_width: Pixels,
    pub(super) right_width: Pixels,
    pub(super) preset: PresetLayout,
    pub(super) review: ReviewLayout,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct PresetLayout {
    pub(super) right_default_open: bool,
    pub(super) compact_rows: bool,
    pub(super) activity_visible: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ReviewLayout {
    pub(super) wrap: bool,
    pub(super) split: bool,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            left_open: true,
            left_width: px(LEFT_DEFAULT),
            right_width: px(crate::design::geometry::shell::RIGHT_DEFAULT_WIDTH),
            preset: PresetLayout {
                activity_visible: true,
                ..PresetLayout::default()
            },
            review: ReviewLayout {
                wrap: false,
                split: false,
            },
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Panes {
    pub(super) left: bool,
    pub(super) right: bool,
}

impl Panes {
    // The drawer is the columns group's last panel, after the list when the list is drawn.
    pub(super) fn drawer(self) -> usize {
        usize::from(self.left) + 1
    }
}

pub(super) fn key(name: &str) -> String {
    format!("{WINDOW}.{name}")
}

pub(crate) fn read<T: DeserializeOwned>(
    key: &str,
    cx: &mut App,
) -> impl Future<Output = Result<Option<T>, OpError>> + use<T> {
    let name = key.to_owned();
    let task = HostClient::global(cx)
        .dispatch(Op::Preference(PreferenceOp::Get { key: name.clone() }), cx);
    async move {
        match task.await? {
            OpResult::Setting(serde_json::Value::Null) => Ok(None),
            OpResult::Setting(value) => serde_json::from_value(value).map(Some).map_err(|error| {
                OpError::Failed(format!(
                    "preference {name} is not the value it was saved as: {error}"
                ))
            }),
            _ => Err(OpError::Failed(format!(
                "preference {name} did not read as a setting"
            ))),
        }
    }
}

fn saved_or<T>(read: Result<Option<T>, OpError>, fallback: T) -> T {
    read.ok().flatten().unwrap_or(fallback)
}

pub(super) fn save(key: &str, value: impl Serialize, cx: &mut App) {
    if let Ok(value) = serde_json::to_value(value) {
        super::dispatch::logged(
            Op::Preference(PreferenceOp::Set {
                key: key.into(),
                value,
            }),
            cx,
        );
    }
}

mod fit;
mod layer;
pub(super) mod panels;
pub(super) mod preset;
pub(super) mod presets;

#[cfg(test)]
mod clamp_tests {
    use gpui::px;

    use super::{LEFT_RANGE, Layout, clamp_width};

    // A width saved before the range was enforced is still drawn at the nearest edge.
    #[test]
    fn an_old_saved_width_is_drawn_at_the_range_edge() {
        assert_eq!(f32::from(clamp_width(px(99_999_999.), LEFT_RANGE)), 420.);
        assert_eq!(f32::from(clamp_width(px(10.), LEFT_RANGE)), 200.);
        assert_eq!(f32::from(clamp_width(px(300.), LEFT_RANGE)), 300.);
    }

    #[test]
    fn the_preset_defaults_match_the_window_defaults() {
        let preset = super::preset::LayoutPreset::default();
        let layout = Layout::default();
        assert_eq!(f32::from(layout.left_width), preset.sidebar.width);
        assert_eq!(f32::from(layout.right_width), preset.drawer.width);
        assert_eq!(layout.left_open, preset.sidebar.default_open);
        assert_eq!(
            layout.preset.activity_visible,
            preset.activity_strip.visible
        );
        assert_eq!(layout.preset.right_default_open, preset.drawer.default_open);
    }
}
