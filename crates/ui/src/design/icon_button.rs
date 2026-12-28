#![expect(
    clippy::disallowed_methods,
    reason = "temporary W0-B allowlist: design wraps the kit button until W2 replaces it"
)]
use std::rc::Rc;

use gpui::{
    App, ClickEvent, Context, ElementId, FocusHandle, IntoElement, RenderOnce, SharedString,
    Styled as _, Window,
};
use kg_kit::component::button::{Button, ButtonVariants as _};
use kg_kit::component::menu::{DropdownMenu as _, PopupMenu};
use kg_kit::component::{Disableable as _, Icon, Selectable as _, Sizable as _};

use crate::design::disabled_ink;

type Pressed = dyn Fn(&ClickEvent, &mut Window, &mut App);
type Menu = dyn Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static;

#[derive(Clone, Copy)]
enum Kind {
    Quiet,
    Primary,
    Secondary,
}

/// A 24-point icon button with one action, its name, and its tooltip.
#[derive(IntoElement)]
pub(crate) struct IconButton {
    id: SharedString,
    icon: Icon,
    label: SharedString,
    tooltip: SharedString,
    kind: Kind,
    selected: bool,
    loading: bool,
    reason: Option<SharedString>,
    focus: Option<FocusHandle>,
    tab_stop: bool,
    on_click: Option<Rc<Pressed>>,
    menu: Option<Rc<Menu>>,
}

impl IconButton {
    pub(crate) fn new(
        id: impl Into<SharedString>,
        icon: impl Into<Icon>,
        label: impl Into<SharedString>,
    ) -> Self {
        Self::with_kind(Kind::Quiet, id, icon, label)
    }

    pub(crate) fn primary(
        id: impl Into<SharedString>,
        icon: impl Into<Icon>,
        label: impl Into<SharedString>,
    ) -> Self {
        Self::with_kind(Kind::Primary, id, icon, label)
    }

    pub(crate) fn secondary(
        id: impl Into<SharedString>,
        icon: impl Into<Icon>,
        label: impl Into<SharedString>,
    ) -> Self {
        Self::with_kind(Kind::Secondary, id, icon, label)
    }

    fn with_kind(
        kind: Kind,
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
            menu: None,
        }
    }

    pub(crate) fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.tooltip = tooltip.into();
        self
    }

    pub(crate) fn selected(mut self) -> Self {
        self.selected = true;
        self
    }

    pub(crate) fn loading(mut self) -> Self {
        self.loading = true;
        self
    }

    pub(crate) fn disabled(mut self, reason: impl Into<SharedString>) -> Self {
        self.reason = Some(reason.into());
        self
    }

    pub(crate) fn focus(mut self, focus: &FocusHandle) -> Self {
        self.focus = Some(focus.clone());
        self
    }

    /// Keeps the button out of the Tab order; it still takes a click.
    pub(crate) fn skip_tab(mut self) -> Self {
        self.tab_stop = false;
        self
    }

    pub(crate) fn on_click(
        mut self,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(on_click));
        self
    }

    pub(crate) fn menu(
        mut self,
        menu: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) -> Self {
        self.menu = Some(Rc::new(menu));
        self
    }
}

impl RenderOnce for IconButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = self.focus.clone().unwrap_or_else(|| {
            crate::design::tab_stop(window, cx, ElementId::Name(self.id.clone()))
        });
        let mut button = Button::new(ElementId::Name(self.id))
            .small()
            .icon(self.icon)
            .accessibility_label(self.label)
            .tooltip(self.tooltip)
            .selected(self.selected)
            .loading(self.loading)
            .tab_stop(self.tab_stop)
            .track_focus(&focus);
        if let Some(reason) = self.reason {
            button = button
                .disabled(true)
                .tooltip(reason)
                .text_color(disabled_ink(cx));
        }
        button = match self.kind {
            Kind::Quiet => button.ghost(),
            Kind::Primary => button.primary(),
            Kind::Secondary => button.outline(),
        };
        if let Some(on_click) = self.on_click {
            button = button.on_click(move |event, window, cx| on_click(event, window, cx));
        }
        match self.menu {
            Some(menu) => button
                .dropdown_menu(move |menu_popup, window, cx| menu(menu_popup, window, cx))
                .into_any_element(),
            None => button.into_any_element(),
        }
    }
}
