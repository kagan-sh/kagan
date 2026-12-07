//! One 24 px ghost icon button, named and tooltipped, for a row or the rail.

use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Disableable as _, Icon, Selectable as _, Sizable as _};
use gpui_kit::{
    App, ClickEvent, ElementId, FocusHandle, IntoElement, RenderOnce, SharedString, Window, px,
};

/// The callback one icon button runs when pressed.
type Pressed = dyn Fn(&ClickEvent, &mut Window, &mut App);

/// A 24 px ghost icon button with one action, its name, and its tooltip.
#[derive(IntoElement)]
pub(crate) struct IconButton {
    id: SharedString,
    icon: Icon,
    label: SharedString,
    tooltip: SharedString,
    selected: bool,
    disabled: bool,
    focus: Option<FocusHandle>,
    tab_stop: bool,
    rounded: Option<f32>,
    on_click: Option<Rc<Pressed>>,
}

impl IconButton {
    pub(crate) fn new(
        id: impl Into<SharedString>,
        icon: impl Into<Icon>,
        label: impl Into<SharedString>,
    ) -> Self {
        let label = label.into();
        Self {
            id: id.into(),
            icon: icon.into(),
            label: label.clone(),
            tooltip: label,
            selected: false,
            disabled: false,
            focus: None,
            tab_stop: true,
            rounded: None,
            on_click: None,
        }
    }

    pub(crate) fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.tooltip = tooltip.into();
        self
    }

    pub(crate) fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub(crate) fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub(crate) fn focus(mut self, focus: &FocusHandle) -> Self {
        self.focus = Some(focus.clone());
        self
    }

    pub(crate) fn tab_stop(mut self, tab_stop: bool) -> Self {
        self.tab_stop = tab_stop;
        self
    }

    pub(crate) fn rounded(mut self, radius: f32) -> Self {
        self.rounded = Some(radius);
        self
    }

    pub(crate) fn on_click(
        mut self,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(on_click));
        self
    }
}

impl RenderOnce for IconButton {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let mut button = Button::new(ElementId::Name(self.id))
            .small()
            .ghost()
            .icon(self.icon)
            .accessibility_label(self.label)
            .tooltip(self.tooltip)
            .selected(self.selected)
            .disabled(self.disabled)
            .tab_stop(self.tab_stop);
        if let Some(radius) = self.rounded {
            button = button.rounded(px(radius));
        }
        if let Some(focus) = &self.focus {
            button = button.track_focus(focus);
        }
        if let Some(on_click) = self.on_click {
            button = button.on_click(move |event, window, cx| on_click(event, window, cx));
        }
        button
    }
}
