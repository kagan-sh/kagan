use std::rc::Rc;

use gpui::{
    App, ClickEvent, Context, FocusHandle, IntoElement, KeyDownEvent, RenderOnce, SharedString,
    Window,
};
use kg_kit::component::Icon;
use kg_kit::component::menu::PopupMenu;

use super::button::{Button, Kind};
use crate::design::fixed;

type Pressed = dyn Fn(&ClickEvent, &mut Window, &mut App);
type KeyDown = dyn Fn(&KeyDownEvent, &mut Window, &mut App);
type Menu = dyn Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static;

#[derive(Clone, Copy)]
enum KindChoice {
    Quiet,
    Primary,
    Secondary,
}

#[derive(IntoElement)]
pub(crate) struct IconButton {
    id: SharedString,
    icon: Icon,
    label: SharedString,
    tooltip: SharedString,
    kind: KindChoice,
    selected: bool,
    loading: bool,
    reason: Option<SharedString>,
    focus: Option<FocusHandle>,
    tab_stop: bool,
    on_click: Option<Rc<Pressed>>,
    on_key_down: Option<Rc<KeyDown>>,
    menu: Option<Rc<Menu>>,
}

impl IconButton {
    pub(crate) fn new(
        id: impl Into<SharedString>,
        icon: impl Into<Icon>,
        label: impl Into<SharedString>,
    ) -> Self {
        Self::with_kind(KindChoice::Quiet, id, icon, label)
    }

    pub(crate) fn primary(
        id: impl Into<SharedString>,
        icon: impl Into<Icon>,
        label: impl Into<SharedString>,
    ) -> Self {
        Self::with_kind(KindChoice::Primary, id, icon, label)
    }

    pub(crate) fn secondary(
        id: impl Into<SharedString>,
        icon: impl Into<Icon>,
        label: impl Into<SharedString>,
    ) -> Self {
        Self::with_kind(KindChoice::Secondary, id, icon, label)
    }

    fn with_kind(
        kind: KindChoice,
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
            kind,
            selected: false,
            loading: false,
            reason: None,
            focus: None,
            tab_stop: true,
            on_click: None,
            on_key_down: None,
            menu: None,
        }
    }

    setters!(
        tooltip(tooltip: impl Into<SharedString>) => tooltip = tooltip.into(),
        disabled(reason: impl Into<SharedString>) => reason = Some(reason.into()),
    );

    pub(crate) fn selected(mut self) -> Self {
        self.selected = true;
        self
    }

    pub(crate) fn loading(mut self) -> Self {
        self.loading = true;
        self
    }

    pub(crate) fn skip_tab(mut self) -> Self {
        self.tab_stop = false;
        self
    }

    common_button_methods!();
}

impl RenderOnce for IconButton {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let kind = match self.kind {
            KindChoice::Quiet => Kind::Quiet,
            KindChoice::Primary => Kind::Primary,
            KindChoice::Secondary => Kind::Secondary,
        };
        let mut button = Button::with_kind(kind, self.id, "")
            .silent()
            .square(fixed::ICON_SLOT)
            .icon(self.icon)
            .accessible_name(self.label)
            .tooltip(self.tooltip);
        if self.selected {
            button = button.selected();
        }
        if self.loading {
            button = button.loading();
        }
        if let Some(reason) = self.reason {
            button = button.disabled(reason);
        }
        if let Some(focus) = self.focus {
            button = button.focus(&focus);
        }
        if !self.tab_stop {
            button = button.skip_tab();
        }
        if let Some(on_click) = self.on_click {
            button = button.on_click(move |event, window, cx| on_click(event, window, cx));
        }
        if let Some(handler) = self.on_key_down {
            button = button.on_key_down(move |event, window, cx| handler(event, window, cx));
        }
        if let Some(menu) = self.menu {
            button = button.menu(move |menu_popup, window, cx| menu(menu_popup, window, cx));
        }
        button
    }
}
