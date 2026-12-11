//! One text button, built by kind: the height, label size, focus handle and disabled reason are
//! fixed here, so a view never rebuilds a kit chain by hand.

use std::rc::Rc;

use gpui_kit::component::button::{Button as KitButton, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu};
use gpui_kit::component::{Disableable as _, Icon, Selectable as _, Sizable as _};
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, ElementId, FocusHandle, InteractiveElement as _,
    IntoElement, ParentElement as _, RenderOnce, Role, SharedString, Styled as _, Window, div, px,
};

use crate::design::{control_height, control_label, fixed};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

/// The callback one button runs when pressed.
type Pressed = dyn Fn(&ClickEvent, &mut Window, &mut App);
/// The menu one button opens, built by the caller's own code.
type Menu = dyn Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static;

/// A button's visual kind. It is a constructor, never an argument.
#[derive(Clone, Copy)]
enum Kind {
    Primary,
    Secondary,
    Quiet,
    Link,
}

impl Kind {
    fn kit(self) -> fn(KitButton) -> KitButton {
        match self {
            Self::Primary => KitButton::primary,
            Self::Secondary => KitButton::outline,
            Self::Quiet => KitButton::ghost,
            Self::Link => KitButton::link,
        }
    }
}

/// A button's height: the 24-point row control, or the 32-point form control.
#[derive(Clone, Copy)]
pub(crate) enum Height {
    Control,
    Form,
}

/// A button with one action, its name, and the focus handle the keyboard reaches.
#[derive(IntoElement)]
pub(crate) struct Button {
    id: SharedString,
    label: SharedString,
    kind: Kind,
    height: Height,
    icon: Option<Icon>,
    tooltip: Option<SharedString>,
    reason: Option<SharedString>,
    loading: bool,
    selected: Option<bool>,
    tab_stop: bool,
    focus: Option<FocusHandle>,
    on_click: Option<Rc<Pressed>>,
    menu: Option<Rc<Menu>>,
}

impl Button {
    fn of(kind: Kind, id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        let label = label.into();
        Self {
            id: id.into(),
            label: label.clone(),
            kind,
            height: Height::Control,
            icon: None,
            tooltip: None,
            reason: None,
            loading: false,
            selected: None,
            tab_stop: true,
            focus: None,
            on_click: None,
            menu: None,
        }
    }

    pub(crate) fn primary(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self::of(Kind::Primary, id, label)
    }

    pub(crate) fn secondary(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self::of(Kind::Secondary, id, label)
    }

    pub(crate) fn quiet(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self::of(Kind::Quiet, id, label)
    }

    pub(crate) fn link(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self::of(Kind::Link, id, label)
    }

    pub(crate) fn height(mut self, height: Height) -> Self {
        self.height = height;
        self
    }

    pub(crate) fn icon(mut self, icon: impl Into<Icon>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    pub(crate) fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    /// Turns the button off and says why: the reason is the tooltip and the control's hint.
    pub(crate) fn disabled(mut self, reason: impl Into<SharedString>) -> Self {
        self.reason = Some(reason.into());
        self
    }

    pub(crate) fn loading(mut self, loading: bool) -> Self {
        self.loading = loading;
        self
    }

    pub(crate) fn selected(mut self, selected: bool) -> Self {
        self.selected = Some(selected);
        self
    }

    pub(crate) fn tab_stop(mut self, tab_stop: bool) -> Self {
        self.tab_stop = tab_stop;
        self
    }

    /// Tracks a handle the caller owns, such as one the page keeps to hand the keyboard to it.
    pub(crate) fn focus(mut self, focus: &FocusHandle) -> Self {
        self.focus = Some(focus.clone());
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

    fn height_px(&self, cx: &App) -> f32 {
        match self.height {
            Height::Control => control_height(cx),
            Height::Form => fixed::FORM_CONTROL_HEIGHT,
        }
    }
}

impl RenderOnce for Button {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = self.focus.clone().unwrap_or_else(|| {
            crate::kagan::tab_stop(window, cx, ElementId::Name(self.id.clone()))
        });
        let disabled = self.reason.is_some();
        let mut button = KitButton::new(ElementId::Name(self.id.clone()))
            .small()
            .tab_stop(self.tab_stop)
            .track_focus(&focus)
            .accessibility_label(self.label.clone())
            .h(px(self.height_px(cx)))
            .child(control_label(self.label.clone(), cx));
        button = (self.kind.kit())(button);
        if let Some(icon) = self.icon {
            button = button.icon(icon);
        }
        if let Some(selected) = self.selected {
            button = button.selected(selected);
        }
        if let Some(reason) = &self.reason {
            button = button.disabled(true).tooltip(reason.clone());
        } else if let Some(tooltip) = self.tooltip {
            button = button.tooltip(tooltip);
        }
        button = button.loading(self.loading);
        if let Some(on_click) = self.on_click {
            button = button.on_click(move |event, window, cx| on_click(event, window, cx));
        }
        let element: AnyElement = match self.menu {
            Some(menu) => button
                .dropdown_menu(move |menu_popup, window, cx| menu(menu_popup, window, cx))
                .into_any_element(),
            None => button.into_any_element(),
        };
        let facts = Facts {
            hint: None,
            role: Role::Button,
            name: self.label,
            value: None,
            disabled,
            selected: self.selected,
            focus: Some(focus),
        };
        div()
            .id(ElementId::Name(self.id))
            .ui_report_as(facts)
            .child(element)
    }
}
