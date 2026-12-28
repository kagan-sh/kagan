use std::rc::Rc;

use gpui::{
    Anchor, AnyElement, App, ClickEvent, Context, ElementId, FocusHandle, InteractiveElement as _,
    IntoElement, KeyDownEvent, MouseButton, ParentElement as _, Pixels, RenderOnce, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    prelude::FluentBuilder as _, px, relative,
};
use kg_kit::base::{A11yDisabledExt as _, GlobalState, TestSupportExt as _};
use kg_kit::component::menu::{DropdownMenuPopover, PopupMenu};
use kg_kit::component::spinner::Spinner;
use kg_kit::component::tooltip::Tooltip;
use kg_kit::component::{ActiveTheme as _, Icon, Selectable, Sizable as _, Size};

use crate::design::{ROW_ONE_LINE, control_height, control_label, fixed, space};
use crate::theme::SpaceStep;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

type Pressed = dyn Fn(&ClickEvent, &mut Window, &mut App);
type KeyDown = dyn Fn(&KeyDownEvent, &mut Window, &mut App);
type Menu = dyn Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Primary,
    Warning,
    Secondary,
    Quiet,
    Link,
    Text,
}

#[derive(Clone, Copy)]
pub(crate) enum Height {
    Auto,
    Control,
    Form,
    Row,
    Fixed(f32),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Observation {
    Reported,
    Silent,
}

#[derive(Clone, Copy)]
enum Shape {
    Fit,
    Fill,
    Round(f32),
    Square(f32),
}

macro_rules! flags {
    ($($name:ident => $field:ident = $val:expr),* $(,)?) => {
        $(pub(crate) fn $name(mut self) -> Self {
            self.$field = $val;
            self
        })*
    };
}

#[derive(IntoElement)]
pub(crate) struct Button {
    id: SharedString,
    label: SharedString,
    accessible_name: Option<SharedString>,
    kind: Kind,
    height: Height,
    width: Option<Pixels>,
    shape: Shape,
    pad_x: Option<SpaceStep>,
    icon: Option<Icon>,
    content: Option<AnyElement>,
    tooltip: Option<SharedString>,
    reason: Option<SharedString>,
    role: Role,
    value: Option<SharedString>,
    loading: bool,
    selected: bool,
    tab_stop: bool,
    observation: Observation,
    focus: Option<FocusHandle>,
    on_click: Option<Rc<Pressed>>,
    on_key_down: Option<Rc<KeyDown>>,
    menu: Option<Rc<Menu>>,
    menu_anchor: Option<Anchor>,
}

impl Button {
    pub(super) fn with_kind(
        kind: Kind,
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            accessible_name: None,
            kind,
            height: if kind == Kind::Text {
                Height::Auto
            } else {
                Height::Control
            },
            width: None,
            shape: Shape::Fit,
            pad_x: None,
            icon: None,
            content: None,
            tooltip: None,
            reason: None,
            role: Role::Button,
            value: None,
            loading: false,
            selected: false,
            tab_stop: true,
            observation: Observation::Reported,
            focus: None,
            on_click: None,
            on_key_down: None,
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

    pub(crate) fn h(mut self, height: impl Into<Pixels>) -> Self {
        self.height = Height::Fixed(f32::from(height.into()));
        self
    }

    pub(crate) fn fill(mut self) -> Self {
        self.shape = Shape::Fill;
        self
    }

    common_button_methods!();

    pub(crate) fn menu_above(mut self) -> Self {
        self.menu_anchor = Some(Anchor::BottomLeft);
        self
    }

    pub(super) fn silent(mut self) -> Self {
        self.observation = Observation::Silent;
        self
    }

    setters!(
        height(height: Height) => height = height,
        w(width: impl Into<Pixels>) => width = Some(width.into()),
        accessible_name(name: impl Into<SharedString>) => accessible_name = Some(name.into()),
        pad_x(step: SpaceStep) => pad_x = Some(step),
        round(size: f32) => shape = Shape::Round(size),
        square(size: f32) => shape = Shape::Square(size),
        content(content: impl IntoElement) => content = Some(content.into_any_element()),
        icon(icon: impl Into<Icon>) => icon = Some(icon.into()),
        tooltip(tip: impl Into<SharedString>) => tooltip = Some(tip.into()),
        role(role: Role) => role = role,
        value(value: impl Into<SharedString>) => value = Some(value.into()),
        disabled(reason: impl Into<SharedString>) => reason = Some(reason.into()),
    );

    flags!(
        loading => loading = true,
        selected => selected = true,
        skip_tab => tab_stop = false,
    );

    fn height_px(&self, cx: &App) -> Option<f32> {
        match self.height {
            Height::Auto => None,
            Height::Control => Some(control_height(cx)),
            Height::Form => Some(fixed::FORM_CONTROL_HEIGHT),
            Height::Row => Some(ROW_ONE_LINE),
            Height::Fixed(height) => Some(height),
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

struct Style {
    bg: gpui::Hsla,
    hover: gpui::Hsla,
    active: gpui::Hsla,
    fg: gpui::Hsla,
    hover_fg: gpui::Hsla,
    active_fg: gpui::Hsla,
    border: Option<gpui::Hsla>,
}

fn same(
    bg: gpui::Hsla,
    hover: gpui::Hsla,
    active: gpui::Hsla,
    fg: gpui::Hsla,
    border: Option<gpui::Hsla>,
) -> Style {
    Style {
        bg,
        hover,
        active,
        fg,
        hover_fg: fg,
        active_fg: fg,
        border,
    }
}

fn style(kind: Kind, selected: bool, disabled: bool, cx: &App) -> Style {
    let t = cx.theme();
    if disabled {
        let (bg, border) = match kind {
            Kind::Primary => (t.action.opacity(0.15), None),
            Kind::Warning => (t.warning.opacity(0.15), None),
            Kind::Secondary => (
                t.input_background().opacity(0.5),
                Some(t.input.opacity(0.5)),
            ),
            Kind::Quiet | Kind::Text | Kind::Link => (t.transparent, None),
        };
        let fg = if kind == Kind::Secondary {
            t.muted_foreground.opacity(0.5)
        } else {
            crate::design::disabled_ink(cx)
        };
        return same(bg, bg, bg, fg, border);
    }
    match kind {
        Kind::Primary => same(
            t.action,
            t.action.opacity(0.94),
            t.action.opacity(0.88),
            t.primary_foreground,
            None,
        ),
        Kind::Warning => same(
            t.warning,
            t.warning.opacity(0.94),
            t.warning.opacity(0.88),
            t.warning_foreground,
            None,
        ),
        Kind::Secondary => {
            let bg = if selected {
                t.input.opacity(0.6)
            } else {
                t.input_background()
            };
            same(
                bg,
                t.input.opacity(0.5),
                t.input.opacity(0.7),
                t.foreground,
                Some(t.input),
            )
        }
        Kind::Quiet => Style {
            bg: if selected { t.border } else { t.transparent },
            hover: if t.mode.is_dark() {
                t.accent.opacity(0.5)
            } else {
                t.accent
            },
            active: t.border,
            fg: t.secondary_foreground,
            hover_fg: t.accent_foreground,
            active_fg: t.secondary_foreground,
            border: None,
        },
        Kind::Link => Style {
            bg: t.transparent,
            hover: t.transparent,
            active: t.transparent,
            fg: t.link,
            hover_fg: t.link_hover,
            active_fg: t.link_active,
            border: None,
        },
        Kind::Text => Style {
            bg: t.transparent,
            hover: t.transparent,
            active: t.transparent,
            fg: t.foreground.opacity(0.9),
            hover_fg: t.foreground,
            active_fg: t.foreground.opacity(0.7),
            border: None,
        },
    }
}

#[derive(IntoElement)]
struct MenuTrigger {
    element: Option<AnyElement>,
}

impl Selectable for MenuTrigger {
    fn selected(self, _: bool) -> Self {
        self
    }

    fn is_selected(&self) -> bool {
        false
    }
}

impl RenderOnce for MenuTrigger {
    fn render(mut self, _: &mut Window, _: &mut App) -> impl IntoElement {
        self.element
            .take()
            .unwrap_or_else(|| div().into_any_element())
    }
}

impl Button {
    fn render_content(&mut self, disabled: bool, cx: &App) -> AnyElement {
        if let Some(content) = self.content.take() {
            return content;
        }
        let mut row = div()
            .flex()
            .items_center()
            .justify_center()
            .min_w_0()
            .gap(px(space(SpaceStep::Xs, cx)));
        if self.loading {
            row = row.child(Spinner::new().with_size(Size::Small));
        } else if let Some(icon) = self.icon.clone() {
            row = row.child(icon.with_size(Size::Small));
        }
        if !self.label.is_empty() {
            let label = control_label(self.label.clone(), cx)
                .id(ElementId::Name(format!("{}-label", self.id).into()))
                .min_w_0()
                .whitespace_nowrap()
                .text_ellipsis()
                .ui_report_as(Facts::label(self.label.clone(), self.label.clone()));
            row = row.child(if disabled {
                label.text_color(crate::design::disabled_ink(cx))
            } else {
                label
            });
        }
        row.into_any_element()
    }

    fn size<S: gpui::Styled>(&self, mut button: S, height: Option<f32>, cx: &App) -> S {
        let padded = !matches!(self.kind, Kind::Link | Kind::Text);
        match self.shape {
            Shape::Fit => {
                if let Some(height) = height {
                    button = button.h(px(height));
                }
                if let Some(width) = self.width {
                    button = button.w(width);
                }
                if padded {
                    let pad = self
                        .pad_x
                        .map_or_else(|| space(SpaceStep::Sm, cx), |step| space(step, cx));
                    button = button.px(px(pad));
                }
            }
            Shape::Fill => {
                button = button.w_full();
                if let Some(height) = height {
                    button = button.h(px(height));
                }
                if padded {
                    let pad = self
                        .pad_x
                        .map_or_else(|| space(SpaceStep::Sm, cx), |step| space(step, cx));
                    button = button.px(px(pad));
                }
            }
            Shape::Round(size) | Shape::Square(size) => {
                button = button.size(px(size)).p_0();
            }
        }
        button
    }

    fn wrap(
        self,
        button: AnyElement,
        name: SharedString,
        focus: FocusHandle,
        disabled: bool,
    ) -> AnyElement {
        let inner = match (self.menu, self.menu_anchor) {
            (Some(menu), anchor) => DropdownMenuPopover::new(
                ElementId::Name(self.id.clone()),
                anchor.unwrap_or(Anchor::TopLeft),
                MenuTrigger {
                    element: Some(button),
                },
                move |menu_popup, window, cx| menu(menu_popup, window, cx),
            )
            .into_any_element(),
            (None, _) => button,
        };
        if self.observation == Observation::Silent {
            return inner;
        }
        let facts = Facts {
            hint: self.reason.or(self.tooltip),
            role: self.role,
            name,
            value: self.value,
            disabled,
            selected: self.selected.then_some(true),
            focus: Some(focus),
        };
        div()
            .id(ElementId::Name(self.id))
            .when(matches!(self.shape, Shape::Fill), gpui::Styled::w_full)
            .ui_report_as(facts)
            .child(inner)
            .into_any_element()
    }

    fn effective_role(&self) -> Role {
        if self.kind == Kind::Link && self.role == Role::Button {
            Role::Link
        } else {
            self.role
        }
    }

    fn rounding(&self, radius: gpui::Pixels) -> gpui::Pixels {
        match self.shape {
            Shape::Round(size) => px(size),
            _ => radius,
        }
    }

    fn focus_handle(&self, window: &mut Window, cx: &mut App) -> FocusHandle {
        self.focus.clone().unwrap_or_else(|| {
            crate::design::tab_stop(window, cx, ElementId::Name(self.id.clone()))
        })
    }

    fn tracking(
        &self,
        window: &mut Window,
        cx: &mut App,
        disabled: bool,
    ) -> (FocusHandle, FocusHandle) {
        let focus = self.focus_handle(window, cx);
        let tracking = focus
            .clone()
            .tab_index(0)
            .tab_stop(self.tab_stop && !disabled);
        (focus, tracking)
    }

    fn frame(mut self, window: &mut Window, cx: &mut App) -> AnyElement {
        let name = self
            .accessible_name
            .clone()
            .unwrap_or_else(|| self.label.clone());
        let disabled = self.reason.is_some();
        let (focus, tracking) = self.tracking(window, cx, disabled);
        let palette = style(self.kind, self.selected, disabled, cx);
        let theme = cx.theme();
        let content = self.render_content(disabled, cx);
        let tooltip = self.reason.clone().or(self.tooltip.clone());
        let loading = self.loading;
        let mut button = div()
            .id(ElementId::Name(self.id.clone()))
            .test_support()
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .line_height(relative(1.25))
            .role(self.effective_role())
            .aria_label(name.clone())
            .when_some(
                tooltip.clone(),
                gpui::StatefulInteractiveElement::aria_description,
            )
            .track_focus(&tracking)
            .focus_visible(move |style| style.border_1().border_color(theme.ring))
            .text_color(palette.fg)
            .on_any_mouse_down(move |event, window, cx| {
                if disabled {
                    if event.button == MouseButton::Left {
                        cx.stop_propagation();
                    }
                } else {
                    window.prevent_default();
                    if event.button == MouseButton::Left {
                        GlobalState::suppress_text_selection(cx);
                        if loading {
                            cx.stop_propagation();
                        }
                    }
                }
            })
            .when_some(
                self.on_click.clone().filter(|_| !disabled),
                |this, on_click| {
                    this.on_click(move |event, window, cx| {
                        if loading {
                            cx.stop_propagation();
                        } else {
                            on_click(event, window, cx);
                        }
                    })
                },
            )
            .when_some(self.on_key_down.clone(), |this, handler| {
                this.on_key_down(move |event, window, cx| handler(event, window, cx))
            });
        button = self.size(button, self.height_px(cx), cx);
        let button: AnyElement = button
            .rounded(self.rounding(theme.radius))
            .bg(palette.bg)
            .text_color(palette.fg)
            .when_some(palette.border, |this, color| {
                this.border_1().border_color(color)
            })
            .when(self.kind == Kind::Text, |this| {
                this.border_b_1()
                    .border_dashed()
                    .border_color(theme.muted_foreground)
            })
            .when(self.kind == Kind::Link, gpui::Styled::text_decoration_1)
            .when(
                self.selected && matches!(self.kind, Kind::Quiet | Kind::Secondary),
                |this| this.bg(palette.bg),
            )
            .hover(move |style_ref| {
                if disabled {
                    style_ref
                } else {
                    style_ref.bg(palette.hover).text_color(palette.hover_fg)
                }
            })
            .active(move |style_ref| {
                if disabled {
                    style_ref
                } else {
                    style_ref.bg(palette.active).text_color(palette.active_fg)
                }
            })
            .when(loading && !disabled, |this| this.opacity(0.8))
            .when_some(tooltip.clone(), |this, tip| {
                this.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            })
            .child(content)
            .a11y_disabled(disabled)
            .into_any_element();
        self.wrap(button, name, focus, disabled)
    }
}

impl RenderOnce for Button {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        self.frame(window, cx)
    }
}

pub(crate) fn quiet(label: impl Into<SharedString>, focus: &FocusHandle, cx: &App) -> Button {
    let label: SharedString = label.into();
    quiet_as(
        ElementId::Name(format!("button-quiet-{label}").into()),
        label,
        focus,
        cx,
    )
}

pub(crate) fn quiet_as(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    focus: &FocusHandle,
    _cx: &App,
) -> Button {
    let id = match id.into() {
        ElementId::Name(name) => name,
        other => SharedString::from(format!("{other:?}")),
    };
    Button::with_kind(Kind::Text, id, label)
        .silent()
        .focus(focus)
}
