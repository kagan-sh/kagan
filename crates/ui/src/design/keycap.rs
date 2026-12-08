//! One key at 24 points, and the chord of them the keyboard page draws.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    RenderOnce, SharedString, Styled as _, Window, div, px,
};

use super::{FOCUS_WIDTH, SpaceStep, TypeScale as _, radius, space};
use crate::ui_observe::UiObserveExt as _;

/// A keycap's height.
pub(crate) const HEIGHT: f32 = 24.;
/// The narrowest a keycap takes before its label gives it width.
pub(crate) const MIN_WIDTH: f32 = 28.;
// The gap between the keys of one chord.
const GAP: f32 = 4.;

/// Whether the 2 pt `ring` frames the keys, which it does while the keyboard is on them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ring {
    Off,
    On,
}

/// What a cap holds: a key, nothing yet, or the key the row waits on.
enum Look {
    Key(SharedString),
    Unset(SharedString),
    /// Empty while the person records, or holding the key a decision would take.
    Waiting(Option<SharedString>),
}

/// One key of a shortcut: `muted` fill and its label, an outline while no key is set, or a
/// dashed `line` while the row waits for the person to press one.
#[derive(IntoElement)]
pub(crate) struct Keycap {
    id: SharedString,
    look: Look,
}

impl Keycap {
    pub(crate) fn new(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            look: Look::Key(label.into()),
        }
    }

    /// A row with no key: the cap is an outline that says so, so the row still has one control.
    pub(crate) fn unset(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            look: Look::Unset(label.into()),
        }
    }

    /// The cap the person's next key fills.
    pub(crate) fn waiting(id: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            look: Look::Waiting(None),
        }
    }

    /// The key a row takes once the person says so, drawn in the waiting look.
    pub(crate) fn waiting_for(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            look: Look::Waiting(Some(label.into())),
        }
    }
}

impl RenderOnce for Keycap {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let cap = div()
            .id(ElementId::Name(self.id))
            .ui_container()
            .h(px(HEIGHT))
            .min_w(px(MIN_WIDTH))
            .px(px(space(SpaceStep::Sm, cx)))
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .rounded(px(radius(cx)))
            .type_caption(cx)
            .text_color(cx.theme().muted_foreground);
        match self.look {
            Look::Key(label) => cap.bg(cx.theme().secondary).child(label),
            Look::Unset(label) => cap.border_1().border_color(cx.theme().border).child(label),
            Look::Waiting(label) => cap
                .border_1()
                .border_dashed()
                .border_color(cx.theme().border)
                .children(label),
        }
    }
}

/// A shortcut's keys, four points apart, inside the 2 pt `ring` while the row has the keyboard.
pub(crate) fn keycaps(keys: Vec<Keycap>, ring: Ring, cx: &App) -> AnyElement {
    let mut row = div()
        .relative()
        .flex()
        .items_center()
        .gap(px(GAP))
        .children(keys);
    if ring == Ring::On {
        // The ring is its own frame just outside the caps, so a key and the focus on it never read
        // alike and the caps keep their 24 points.
        row = row.child(
            div()
                .absolute()
                .top(px(-FOCUS_WIDTH))
                .left(px(-FOCUS_WIDTH))
                .right(px(-FOCUS_WIDTH))
                .bottom(px(-FOCUS_WIDTH))
                .border_2()
                .border_color(cx.theme().ring)
                .rounded(px(radius(cx) + FOCUS_WIDTH)),
        );
    }
    row.into_any_element()
}
