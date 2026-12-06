#[cfg(test)]
pub(crate) mod tests;
use std::future::Future;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Disableable as _, IconName, Sizable as _};
use gpui_kit::{Action, App, ElementId, Hsla, IntoElement, Pixels, Role, SharedString, Window, px};
use kg_core::Workspace;
use kg_domain::{Op, OpError, OpResult, PreferenceOp};
use serde::{Serialize, de::DeserializeOwned};

use super::right;
use crate::ui_registry::Facts;

const WINDOW: &str = "main";

const LEFT_DEFAULT: f32 = 256.;
pub(super) const LEFT_RANGE: (f32, f32) = kg_domain::prefs::LEFT_WIDTH_RANGE;

pub(super) const CENTER_MIN: f32 = 480.;
pub(super) const RAIL_WIDTH: f32 = 48.;

pub(super) const RIGHT_OVERLAY: &str = "RightOverlay";
pub(super) const LEFT_OVERLAY: &str = "LeftOverlay";

const LEFT_SCRIM: f32 = 0.5;

fn left_scrim(cx: &App) -> Hsla {
    cx.theme().background.opacity(LEFT_SCRIM)
}

pub(super) fn clamp_width(width: Pixels, range: (f32, f32)) -> Pixels {
    px(f32::from(width).clamp(range.0, range.1))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Layout {
    pub(super) left_open: bool,
    pub(super) right_open: bool,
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
            right_open: true,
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

pub(super) fn right_index(left_open: bool) -> usize {
    if left_open { 2 } else { 1 }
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

struct ToggleFace {
    open: bool,
    disabled: bool,
    icons: (IconName, IconName),
}

fn toggle(
    id: &'static str,
    name: &'static str,
    face: ToggleFace,
    action: impl Action + Clone,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let ToggleFace {
        open,
        disabled,
        icons,
    } = face;
    let icon = if open { icons.0 } else { icons.1 };
    let focus = super::tab_stop(window, cx, SharedString::from(format!("{id}-focus")));
    let button = bar_button(id, name.into(), icon, disabled, action, cx).track_focus(&focus);
    let facts = Facts {
        role: Role::Button,
        name: name.into(),
        value: Some(if open { "shown" } else { "hidden" }.into()),
        disabled,
        selected: None,
        hint: None,
        focus: Some(focus),
    };
    super::controls::reported(id, facts, button)
}

pub(super) fn bar_button(
    id: &str,
    name: SharedString,
    icon: IconName,
    disabled: bool,
    action: impl Action + Clone,
    cx: &App,
) -> Button {
    let tip = super::controls::tip(&name, &action, cx);
    Button::new(ElementId::Name(SharedString::from(format!("{id}-button"))))
        .small()
        .ghost()
        .icon(icon)
        .accessibility_label(name)
        .tooltip(tip)
        .disabled(disabled)
        .on_click(move |_, window, cx| window.dispatch_action(Box::new(action.clone()), cx))
}

mod button;
mod chrome;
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
