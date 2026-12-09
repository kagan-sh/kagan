//! A 28 px sidebar row: a mark, a title that keeps its width, and one action over its end.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Background, Div, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Styled as _, div, linear_color_stop, linear_gradient, px,
};

use crate::theme::{SpaceStep, radius, row_height, space};
use crate::ui_observe::UiObserveExt as _;

/// The room the action's fade takes at the row's end.
const FADE: f32 = 16.;

/// How faint a selected row's action is until the pointer or the keyboard reaches the row.
pub(crate) const FAINT: f32 = 0.55;

/// A row's title, a leading mark, and one trailing action shown only while the row is in use.
pub(crate) struct Row {
    id: SharedString,
    leading: Option<AnyElement>,
    title: AnyElement,
    trailing: Option<AnyElement>,
    selected: bool,
    focused: bool,
    hovered: bool,
}

impl Row {
    pub(crate) fn new(id: impl Into<SharedString>, title: impl IntoElement) -> Self {
        Self {
            id: id.into(),
            leading: None,
            title: title.into_any_element(),
            trailing: None,
            selected: false,
            focused: false,
            hovered: false,
        }
    }

    pub(crate) fn leading(mut self, mark: impl IntoElement) -> Self {
        self.leading = Some(mark.into_any_element());
        self
    }

    pub(crate) fn trailing(mut self, action: impl IntoElement) -> Self {
        self.trailing = Some(action.into_any_element());
        self
    }

    pub(crate) fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub(crate) fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    /// Pins the hover look, so the gallery can show it beside the other states.
    pub(crate) fn hovered(mut self, hovered: bool) -> Self {
        self.hovered = hovered;
        self
    }

    pub(crate) fn build(self, cx: &App) -> gpui_kit::Stateful<Div> {
        let height = row_height(cx);
        let pad = space(SpaceStep::Sm, cx);
        let base = crate::theme::sky(cx);
        let hover = cx.theme().list_hover;
        let fill = if self.selected {
            cx.theme().sidebar_accent
        } else if self.hovered {
            hover
        } else {
            base
        };
        let shows_action = self.selected || self.focused || self.hovered;
        // The selected row keeps its action in view, so it takes its room from the title. It is
        // faint until the pointer or the keyboard reaches the row, then full ink.
        let at_rest = self.selected && !self.focused && !self.hovered;
        let id = self.id;
        let title_id = format!("{id}-title");
        let mut row = div()
            .id(ElementId::Name(id))
            .group("design-row")
            .h(px(height))
            .w_full()
            .min_h(px(height))
            .max_h(px(height))
            .flex_shrink_0()
            .px(px(pad))
            .gap(px(space(SpaceStep::Sm, cx)))
            .flex()
            .items_center()
            .rounded(px(radius(cx)))
            .bg(fill)
            .when(!self.selected, move |row| {
                row.hover(move |line| line.bg(hover))
            })
            .focus_visible(|line| line.border_1().border_color(cx.theme().ring));
        if let Some(mark) = self.leading {
            let ink = cx.theme().foreground;
            let muted = cx.theme().muted_foreground;
            row = row.child(
                div()
                    .flex_shrink_0()
                    .text_color(if self.selected || self.focused {
                        ink
                    } else {
                        muted
                    })
                    .group_hover("design-row", move |lead| lead.text_color(ink))
                    .child(mark),
            );
        }
        row = row.child(
            div()
                .id(ElementId::Name(title_id.into()))
                .ui_container()
                .flex_1()
                .min_w_0()
                .child(self.title),
        );
        if let Some(action) = self.trailing {
            let follows_hover = !self.selected && !self.hovered;
            let solid = div()
                .h_full()
                .flex()
                .items_center()
                .bg(fill)
                .when(follows_hover, move |solid| {
                    solid.group_hover("design-row", move |line| line.bg(hover))
                })
                .child(action);
            row = row.child(if self.selected {
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .when(at_rest, |action| action.opacity(FAINT))
                    .group_hover("design-row", |action| action.opacity(1.))
                    .child(solid)
            } else {
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .right(px(pad))
                    .flex()
                    .items_center()
                    .when(!shows_action, gpui_kit::Styled::invisible)
                    .group_hover("design-row", gpui_kit::Styled::visible)
                    .child(fade(fill, follows_hover.then_some(hover)))
                    .child(solid)
            });
        }
        row
    }
}

// The title runs under the action, so its last letters fade into the row rather than ending hard.
fn fade(fill: Hsla, hover: Option<Hsla>) -> Div {
    let line = div().w(px(FADE)).h_full().bg(gradient(fill));
    match hover {
        Some(hover) => line.group_hover("design-row", move |line| line.bg(gradient(hover))),
        None => line,
    }
}

fn gradient(fill: Hsla) -> Background {
    linear_gradient(
        90.,
        linear_color_stop(fill.opacity(0.), 0.),
        linear_color_stop(fill, 1.),
    )
}
