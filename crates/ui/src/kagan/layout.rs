use std::future::Future;

use gpui_kit::{App, Pixels, px};
use kg_core::Workspace;
use kg_domain::{Op, OpError, OpResult, PreferenceOp};
use serde::{Serialize, de::DeserializeOwned};

use super::right;
use crate::design::fixed::PAGE_INSET;

const WINDOW: &str = "main";

const LEFT_DEFAULT: f32 = 256.;
pub(super) const LEFT_RANGE: (f32, f32) = kg_domain::prefs::LEFT_WIDTH_RANGE;

pub(super) const CENTER_MIN: f32 = 480.;
// The page's inset and the 1-point edge of its surface, on each side of the work column.
const PAGE_EDGE: f32 = PAGE_INSET + 1.;
// The centre panel holds the 480-point work column with the page's edges either side.
pub(super) const CENTER_PANEL_MIN: f32 = CENTER_MIN + 2. * PAGE_EDGE;
pub(super) const RAIL_WIDTH: f32 = 48.;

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
    pub(super) review: ReviewLayout,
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
            right_width: px(right::WIDTH),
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
    let task = Workspace::dispatch(Op::Preference(PreferenceOp::Get { key: name.clone() }), cx);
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
mod panels;

#[cfg(test)]
mod clamp_tests {
    use gpui_kit::px;

    use super::{LEFT_RANGE, clamp_width};

    // A width saved before the range was enforced is still drawn at the nearest edge.
    #[test]
    fn an_old_saved_width_is_drawn_at_the_range_edge() {
        assert_eq!(f32::from(clamp_width(px(99_999_999.), LEFT_RANGE)), 420.);
        assert_eq!(f32::from(clamp_width(px(10.), LEFT_RANGE)), 200.);
        assert_eq!(f32::from(clamp_width(px(300.), LEFT_RANGE)), 300.);
    }
}
