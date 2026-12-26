use std::rc::Rc;

use gpui::{
    App, ClickEvent, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    RenderOnce, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Toggled, Window,
    div, prelude::FluentBuilder as _, px,
};
use kg_kit::base::A11yDisabledExt as _;
use kg_kit::component::{ActiveTheme as _, Icon, Sizable as _};
use kg_kit::icons::IconName;

use super::{SpaceStep, TypeScale as _, radius, space};
use crate::theme::FOCUS_WIDTH;

type Pressed = dyn Fn(&ClickEvent, &mut Window, &mut App);

#[derive(IntoElement)]
pub(crate) struct Checkbox {
    id: SharedString,
    label: Option<SharedString>,
    checked: bool,
    disabled: bool,
    tab_stop: bool,
    on_click: Option<Rc<Pressed>>,
}

impl Checkbox {
    pub(crate) fn new(id: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: None,
            checked: false,
            disabled: false,
            tab_stop: true,
            on_click: None,
        }
    }

    pub(crate) fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub(crate) fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    pub(crate) fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub(crate) fn tab_stop(mut self, tab_stop: bool) -> Self {
        self.tab_stop = tab_stop;
        self
    }

    pub(crate) fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Checkbox {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = crate::design::tab_stop(
            window,
            cx,
            ElementId::Name(format!("{}-focus", self.id).into()),
        );
        let theme = cx.theme();
        let label = self.label.clone();
        let checked = self.checked;
        let disabled = self.disabled;
        let (fill, edge, ink) = match (disabled, checked) {
            (false, true) => (theme.primary, theme.primary, theme.primary_foreground),
            (false, false) => (
                theme.input_background(),
                theme.muted_foreground,
                theme.foreground,
            ),
            (true, true) => (
                theme.primary.opacity(0.5),
                theme.primary.opacity(0.5),
                theme.primary_foreground.opacity(0.5),
            ),
            (true, false) => (
                theme.input_background(),
                theme.muted_foreground.opacity(0.5),
                theme.muted_foreground,
            ),
        };
        let mut row = div()
            .id(ElementId::Name(self.id))
            .flex()
            .items_center()
            .gap(px(space(SpaceStep::Sm, cx)))
            .rounded(px(radius(cx)))
            .border(px(FOCUS_WIDTH))
            .border_color(theme.transparent)
            .role(Role::CheckBox)
            .aria_toggled(if checked {
                Toggled::True
            } else {
                Toggled::False
            });
        if let Some(label) = label.clone() {
            row = row.aria_label(label);
        }
        if self.tab_stop && (!disabled || focus.is_focused(window)) {
            row = row
                .track_focus(&focus.tab_stop(!disabled))
                .focus_visible(|line| line.border_color(theme.ring));
        }
        if !disabled && let Some(on_click) = self.on_click {
            let click = on_click.clone();
            row = row
                .cursor_pointer()
                .on_click(move |event, window, cx| {
                    if !matches!(event, ClickEvent::Keyboard(_)) {
                        click(event, window, cx);
                    }
                })
                .on_key_down(move |event, window, cx| {
                    if super::activation_key(&event.keystroke) {
                        cx.stop_propagation();
                        on_click(&ClickEvent::default(), window, cx);
                    }
                });
        }
        row.child(
            div()
                .size(px(16.))
                .flex()
                .flex_shrink_0()
                .items_center()
                .justify_center()
                .rounded(theme.radius.min(px(4.)))
                .border_1()
                .border_color(edge)
                .bg(fill)
                .when(checked, |block| {
                    block.child(Icon::new(IconName::Check).xsmall().text_color(ink))
                }),
        )
        .when_some(label, |row, label| {
            row.child(
                div()
                    .type_body(cx)
                    .text_color(if disabled {
                        crate::design::disabled_ink(cx)
                    } else {
                        theme.foreground
                    })
                    .child(label),
            )
        })
        .a11y_disabled(disabled)
    }
}
