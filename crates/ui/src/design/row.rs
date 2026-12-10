//! A 28 px sidebar row: a mark, a title that keeps its width, and one action after its end.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Div, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, div, px,
};

use crate::theme::{SpaceStep, radius, row_height, space};
use crate::ui_observe::UiObserveExt as _;

// The opacity a row's controls keep at rest where they are drawn faint, such as a chosen project.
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
            row = row.child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .when(!shows_action, gpui_kit::Styled::invisible)
                    .group_hover("design-row", gpui_kit::Styled::visible)
                    .child(action),
            );
        }
        row
    }
}
