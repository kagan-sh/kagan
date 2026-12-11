use std::rc::Rc;

use gpui_kit::component::button::{Button as KitButton, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Selectable as _, Sizable as _,
};
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, ElementId, FocusHandle, InteractiveElement as _,
    IntoElement, ParentElement as _, RenderOnce, Role, SharedString, Styled as _, Window, div, px,
};

use crate::design::{control_height, control_label, fixed, palette_tokens, token_color};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

type Pressed = dyn Fn(&ClickEvent, &mut Window, &mut App);
type Menu = dyn Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static;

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

#[derive(Clone, Copy)]
pub(crate) enum Height {
    Control,
    Form,
}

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
    selected: bool,
    tab_stop: bool,
    focus: Option<FocusHandle>,
    on_click: Option<Rc<Pressed>>,
    menu: Option<Rc<Menu>>,
}

impl Button {
    fn with_kind(kind: Kind, id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            kind,
            height: Height::Control,
            icon: None,
            tooltip: None,
            reason: None,
            loading: false,
            selected: false,
            tab_stop: true,
            focus: None,
            on_click: None,
            menu: None,
        }
    }

    pub(crate) fn primary(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self::with_kind(Kind::Primary, id, label)
    }

    pub(crate) fn secondary(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self::with_kind(Kind::Secondary, id, label)
    }

    pub(crate) fn quiet(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self::with_kind(Kind::Quiet, id, label)
    }

    pub(crate) fn link(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self::with_kind(Kind::Link, id, label)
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

    pub(crate) fn loading(mut self) -> Self {
        self.loading = true;
        self
    }

    pub(crate) fn selected(mut self) -> Self {
        self.selected = true;
        self
    }

    /// Keeps the button out of the Tab order; it still takes a click.
    pub(crate) fn skip_tab(mut self) -> Self {
        self.tab_stop = false;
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
        let mut label = control_label(self.label.clone(), cx)
            .id(ElementId::Name(format!("{}-label", self.id).into()))
            .ui_report_as(Facts::label(self.label.clone(), self.label.clone()));
        if disabled {
            label = label.text_color(token_color(palette_tokens(cx).muted));
        }
        let mut button = KitButton::new(ElementId::Name(self.id.clone()))
            .small()
            .tab_stop(self.tab_stop)
            .track_focus(&focus)
            .accessibility_label(self.label.clone())
            .h(px(self.height_px(cx)))
            .child(label);
        button = (self.kind.kit())(button);
        if let Some(icon) = self.icon {
            button = button.icon(icon);
        }
        if self.selected {
            button = button.selected(true);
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
            hint: self.reason,
            role: Role::Button,
            name: self.label,
            value: None,
            disabled,
            selected: self.selected.then_some(true),
            focus: Some(focus),
        };
        div()
            .id(ElementId::Name(self.id))
            .ui_report_as(facts)
            .child(element)
    }
}

/// The sentence's quiet door: its words in ink over a dashed hairline, with its own Tab stop.
pub(crate) fn quiet(label: impl Into<SharedString>, focus: &FocusHandle, cx: &App) -> KitButton {
    let label: SharedString = label.into();
    quiet_as(
        ElementId::Name(format!("button-quiet-{label}").into()),
        label,
        focus,
        cx,
    )
}

/// The same door under an id of its own, for a label a person can set.
pub(crate) fn quiet_as(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    focus: &FocusHandle,
    cx: &App,
) -> KitButton {
    KitButton::new(id)
        .text()
        .label(label)
        .border_b_1()
        .border_dashed()
        .border_color(cx.theme().muted_foreground)
        .track_focus(focus)
        .tab_stop(true)
}
