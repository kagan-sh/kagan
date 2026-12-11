//! One 24-point icon button, named and tooltipped, for a row or the foot.

use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Disableable as _, Icon, Selectable as _, Sizable as _};
use gpui_kit::{
    App, ClickEvent, ElementId, FocusHandle, IntoElement, RenderOnce, SharedString, Window,
};

/// The callback one icon button runs when pressed.
type Pressed = dyn Fn(&ClickEvent, &mut Window, &mut App);

/// An icon button's visual kind. It is a constructor, never an argument.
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
}

impl IconButton {
    pub(crate) fn new(
        id: impl Into<SharedString>,
        icon: impl Into<Icon>,
        label: impl Into<SharedString>,
    ) -> Self {
        Self::of(Kind::Quiet, id, icon, label)
    }

    pub(crate) fn primary(
        id: impl Into<SharedString>,
        icon: impl Into<Icon>,
        label: impl Into<SharedString>,
    ) -> Self {
        Self::of(Kind::Primary, id, icon, label)
    }

    pub(crate) fn secondary(
        id: impl Into<SharedString>,
        icon: impl Into<Icon>,
        label: impl Into<SharedString>,
    ) -> Self {
        Self::of(Kind::Secondary, id, icon, label)
    }

    fn of(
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

    pub(crate) fn loading(mut self, loading: bool) -> Self {
        self.loading = loading;
        self
    }

    /// Turns the button off and says why: the reason is its tooltip.
    pub(crate) fn disabled(mut self, reason: impl Into<SharedString>) -> Self {
        self.reason = Some(reason.into());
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

    pub(crate) fn on_click(
        mut self,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(on_click));
        self
    }
}

impl RenderOnce for IconButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = self.focus.clone().unwrap_or_else(|| {
            crate::kagan::tab_stop(window, cx, ElementId::Name(self.id.clone()))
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
            button = button.disabled(true).tooltip(reason);
        }
        button = match self.kind {
            Kind::Quiet => button.ghost(),
            Kind::Primary => button.primary(),
            Kind::Secondary => button.outline(),
        };
        if let Some(on_click) = self.on_click {
            button = button.on_click(move |event, window, cx| on_click(event, window, cx));
        }
        button
    }
}
