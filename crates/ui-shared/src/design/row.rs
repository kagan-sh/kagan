use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, Div, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, div, px,
};
use kg_kit::component::ActiveTheme as _;

use super::layout::{PointerMode, pointer_mode};
use crate::theme::{FOCUS_WIDTH, SpaceStep, radius, row_height, space};
use crate::ui_observe::UiObserveExt as _;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Surface {
    List,
    Card,
}

/// A row's title, a leading mark, and one trailing action shown only while the row is in use.
pub struct Row {
    id: SharedString,
    leading: Option<AnyElement>,
    title: AnyElement,
    trailing: Option<AnyElement>,
    pub selected: bool,
    surface: Surface,
    focused: bool,
}

impl Row {
    pub fn new(id: impl Into<SharedString>, title: impl IntoElement) -> Self {
        Self {
            id: id.into(),
            leading: None,
            title: title.into_any_element(),
            trailing: None,
            selected: false,
            surface: Surface::List,
            focused: false,
        }
    }

    #[must_use]
    pub fn on_card(mut self) -> Self {
        self.surface = Surface::Card;
        self
    }

    pub fn leading(mut self, mark: impl IntoElement) -> Self {
        self.leading = Some(mark.into_any_element());
        self
    }

    pub fn trailing(mut self, action: impl IntoElement) -> Self {
        self.trailing = Some(action.into_any_element());
        self
    }

    #[must_use]
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    #[must_use]
    pub fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    pub fn build(self, cx: &App) -> gpui::Stateful<Div> {
        let height = row_height(cx);
        let pad = space(SpaceStep::Sm, cx);
        let hover = cx.theme().list_hover;
        let transparent = cx.theme().transparent;
        let (fill, edge) = if self.selected {
            if self.surface == Surface::Card {
                (cx.theme().background, cx.theme().muted_foreground)
            } else {
                (cx.theme().sidebar_accent, transparent)
            }
        } else {
            (transparent, transparent)
        };
        let shows_action = self.selected || self.focused;
        let hover_reveal = pointer_mode(cx) == PointerMode::Hover;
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
            .px(px(pad - FOCUS_WIDTH))
            .gap(px(space(SpaceStep::Sm, cx)))
            .flex()
            .items_center()
            .rounded(px(radius(cx)))
            .bg(fill)
            .border(px(FOCUS_WIDTH))
            .border_color(edge)
            .when(!self.selected, move |line| {
                line.hover(move |line| line.bg(hover))
            })
            .focus_visible(|line| line.border_color(cx.theme().ring));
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
                    .when(hover_reveal && !shows_action, gpui::Styled::invisible)
                    .group_hover("design-row", gpui::Styled::visible)
                    .child(action),
            );
        }
        row
    }
}
