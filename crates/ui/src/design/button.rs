#![expect(
    clippy::disallowed_methods,
    reason = "temporary W0-B allowlist: design wraps the kit button until W2 replaces it"
)]
use std::rc::Rc;

use gpui::{
    Anchor, AnyElement, App, ClickEvent, Context, ElementId, FocusHandle, InteractiveElement as _,
    IntoElement, ParentElement as _, RenderOnce, Role, SharedString, Styled as _, Window, div, px,
};
use kg_kit::component::button::{Button as KitButton, ButtonVariants as _};
use kg_kit::component::menu::{DropdownMenu as _, PopupMenu};
use kg_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Placement, Selectable, Sizable as _,
};

use crate::design::{ROW_ONE_LINE, control_height, control_label, fixed, space};
use crate::theme::SpaceStep;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

type Pressed = dyn Fn(&ClickEvent, &mut Window, &mut App);
type Menu = dyn Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static;

#[derive(Clone, Copy)]
enum Kind {
    Primary,
    Warning,
    Secondary,
    Quiet,
    Link,
}

impl Kind {
    fn kit(self) -> fn(KitButton) -> KitButton {
        match self {
            Self::Primary => KitButton::primary,
            Self::Warning => KitButton::warning,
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
    Row,
}

#[derive(Clone, Copy)]
enum Shape {
    Fit,
    Fill,
    Round(f32),
}

#[derive(IntoElement)]
pub(crate) struct Button {
    id: SharedString,
    label: SharedString,
    accessible_name: Option<SharedString>,
    kind: Kind,
    height: Height,
    shape: Shape,
    pad_x: Option<SpaceStep>,
    icon: Option<Icon>,
    content: Option<AnyElement>,
    tooltip: Option<SharedString>,
    tooltip_placement: Option<Placement>,
    reason: Option<SharedString>,
    role: Role,
    value: Option<SharedString>,
    loading: bool,
    selected: bool,
    tab_stop: bool,
    focus: Option<FocusHandle>,
    on_click: Option<Rc<Pressed>>,
    menu: Option<Rc<Menu>>,
    menu_anchor: Option<Anchor>,
}

impl Button {
    fn with_kind(kind: Kind, id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            accessible_name: None,
            kind,
            height: Height::Control,
            shape: Shape::Fit,
            pad_x: None,
            icon: None,
            content: None,
            tooltip: None,
            tooltip_placement: None,
            reason: None,
            role: Role::Button,
            value: None,
            loading: false,
            selected: false,
            tab_stop: true,
            focus: None,
            on_click: None,
            menu: None,
            menu_anchor: None,
        }
    }

    pub(crate) fn primary(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self::with_kind(Kind::Primary, id, label)
    }

    pub(crate) fn warning(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self::with_kind(Kind::Warning, id, label)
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

    pub(crate) fn accessible_name(mut self, name: impl Into<SharedString>) -> Self {
        self.accessible_name = Some(name.into());
        self
    }

    pub(crate) fn fill(mut self) -> Self {
        self.shape = Shape::Fill;
        self
    }

    pub(crate) fn pad_x(mut self, step: SpaceStep) -> Self {
        self.pad_x = Some(step);
        self
    }

    pub(crate) fn round(mut self, size: f32) -> Self {
        self.shape = Shape::Round(size);
        self
    }

    pub(crate) fn content(mut self, content: impl IntoElement) -> Self {
        self.content = Some(content.into_any_element());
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

    pub(crate) fn tooltip_placement(mut self, placement: Placement) -> Self {
        self.tooltip_placement = Some(placement);
        self
    }

    pub(crate) fn role(mut self, role: Role) -> Self {
        self.role = role;
        self
    }

    pub(crate) fn value(mut self, value: impl Into<SharedString>) -> Self {
        self.value = Some(value.into());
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

    pub(crate) fn menu_above(mut self) -> Self {
        self.menu_anchor = Some(Anchor::BottomLeft);
        self
    }

    fn height_px(&self, cx: &App) -> f32 {
        match self.height {
            Height::Control => control_height(cx),
            Height::Form => fixed::FORM_CONTROL_HEIGHT,
            Height::Row => ROW_ONE_LINE,
        }
    }
}

impl Selectable for Button {
    fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.selected
    }
}

impl RenderOnce for Button {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let height = self.height_px(cx);
        let accessible_name = self.accessible_name.unwrap_or_else(|| self.label.clone());
        let focus = self.focus.clone().unwrap_or_else(|| {
            crate::design::tab_stop(window, cx, ElementId::Name(self.id.clone()))
        });
        let disabled = self.reason.is_some();
        let child = if let Some(content) = self.content {
            content
        } else {
            let mut label = control_label(self.label.clone(), cx)
                .id(ElementId::Name(format!("{}-label", self.id).into()))
                .ui_report_as(Facts::label(self.label.clone(), self.label.clone()));
            if disabled {
                label = label.text_color(crate::design::disabled_ink(cx));
            }
            label.into_any_element()
        };
        let mut button = KitButton::new(ElementId::Name(self.id.clone()))
            .small()
            .tab_stop(self.tab_stop)
            .track_focus(&focus)
            .accessibility_label(accessible_name.clone())
            .child(child);
        match self.shape {
            Shape::Fit => button = button.h(px(height)),
            Shape::Fill => button = button.h(px(height)).w_full(),
            Shape::Round(size) => button = button.size(px(size)).p_0().rounded(px(size)),
        }
        if let Some(step) = self.pad_x {
            button = button.px(px(space(step, cx)));
        }
        button = (self.kind.kit())(button);
        if let Some(icon) = self.icon {
            button = button.icon(icon);
        }
        if self.selected {
            button = button.selected(true);
        }
        if let Some(reason) = &self.reason {
            button = button.disabled(true).tooltip(reason.clone());
        } else if let Some(tooltip) = &self.tooltip {
            button = button.tooltip(tooltip.clone());
        }
        if let Some(placement) = self.tooltip_placement {
            button = button.tooltip_placement(placement);
        }
        button = button.loading(self.loading);
        if let Some(on_click) = self.on_click {
            button = button.on_click(move |event, window, cx| on_click(event, window, cx));
        }
        let element: AnyElement = match (self.menu, self.menu_anchor) {
            (Some(menu), Some(anchor)) => button
                .dropdown_menu_with_anchor(anchor, move |menu_popup, window, cx| {
                    menu(menu_popup, window, cx)
                })
                .into_any_element(),
            (Some(menu), None) => button
                .dropdown_menu(move |menu_popup, window, cx| menu(menu_popup, window, cx))
                .into_any_element(),
            (None, _) => button.into_any_element(),
        };
        let facts = Facts {
            hint: self.reason.or(self.tooltip),
            role: self.role,
            name: accessible_name,
            value: self.value,
            disabled,
            selected: self.selected.then_some(true),
            focus: Some(focus),
        };
        let mut root = div().id(ElementId::Name(self.id)).ui_report_as(facts);
        if matches!(self.shape, Shape::Fill) {
            root = root.w_full();
        }
        root.child(element)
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
        .text_size(px(crate::theme::type_body(cx)))
        .border_b_1()
        .border_dashed()
        .border_color(cx.theme().muted_foreground)
        .track_focus(focus)
        .tab_stop(true)
}
