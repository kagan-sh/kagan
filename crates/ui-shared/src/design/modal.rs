use std::collections::HashMap;
use std::rc::Rc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, FocusHandle, FontWeight, Global,
    InteractiveElement as _, IntoElement, KeyBinding, MouseButton, ParentElement as _, Render,
    Role, SharedString, StatefulInteractiveElement as _, Styled as _, WeakFocusHandle, Window, div,
    px,
};
use kg_kit::base::FocusTrapElement as _;
use kg_kit::base::actions::{Cancel, Confirm};
use kg_kit::component::ActiveTheme as _;

use super::{SpaceStep, TypeScale as _, scrim, space};
use crate::ui_observe::UiObserveExt as _;

const CONTEXT: &str = "KaganModal";

type Build = dyn Fn(&mut Window, &mut App) -> AnyElement;
type ConfirmDecision = dyn Fn(&Confirm, &mut Window, &mut App) -> bool;
type Decision = dyn Fn(&mut Window, &mut App) -> bool;
type Hook = dyn Fn(&mut Window, &mut App);

#[derive(Clone)]
enum Slot {
    Text(SharedString),
    Build(Rc<Build>),
}

fn slot_build(build: impl Fn(&mut Window, &mut App) -> AnyElement + 'static) -> Slot {
    Slot::Build(Rc::new(build))
}

fn render_slot(slot: &Slot, header: bool, window: &mut Window, cx: &mut App) -> AnyElement {
    match slot {
        Slot::Build(build) => build(window, cx),
        Slot::Text(text) if header => div()
            .type_title(cx)
            .font_weight(FontWeight::SEMIBOLD)
            .child(text.clone())
            .into_any_element(),
        Slot::Text(text) => div()
            .type_body(cx)
            .text_color(cx.theme().muted_foreground)
            .child(text.clone())
            .into_any_element(),
    }
}

macro_rules! setters {
    ($($name:ident($arg:ident: $ty:ty) => $field:ident = $val:expr),* $(,)?) => {
        $(pub fn $name(mut self, $arg: $ty) -> Self {
            self.$field = $val;
            self
        })*
    };
}

#[derive(Clone, Default)]
pub struct Modal {
    focus: Option<FocusHandle>,
    previous_focus: Option<WeakFocusHandle>,
    header: Option<Slot>,
    description: Option<Slot>,
    body: Option<Slot>,
    footer: Option<Slot>,
    width: Option<f32>,
    backdrop_dismiss: bool,
    on_ok: Option<Rc<ConfirmDecision>>,
    on_cancel: Option<Rc<Decision>>,
    on_close: Option<Rc<Hook>>,
}

impl Modal {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    setters!(
        title(title: impl Into<SharedString>) => header = Some(Slot::Text(title.into())),
        header(build: impl Fn(&mut Window, &mut App) -> AnyElement + 'static) => header = Some(slot_build(build)),
        description_text(text: impl Into<SharedString>) => description = Some(Slot::Text(text.into())),
        description(build: impl Fn(&mut Window, &mut App) -> AnyElement + 'static) => description = Some(slot_build(build)),
        body(build: impl Fn(&mut Window, &mut App) -> AnyElement + 'static) => body = Some(slot_build(build)),
        footer(build: impl Fn(&mut Window, &mut App) -> AnyElement + 'static) => footer = Some(slot_build(build)),
        width(width: f32) => width = Some(width),
        backdrop_dismiss(dismiss: bool) => backdrop_dismiss = dismiss,
        on_ok(handler: impl Fn(&Confirm, &mut Window, &mut App) -> bool + 'static) => on_ok = Some(Rc::new(handler)),
        on_cancel(handler: impl Fn(&mut Window, &mut App) -> bool + 'static) => on_cancel = Some(Rc::new(handler)),
        on_close(handler: impl Fn(&mut Window, &mut App) + 'static) => on_close = Some(Rc::new(handler)),
    );

    pub fn open(mut self, window: &mut Window, cx: &mut App) {
        let window_id = window.window_handle().window_id();
        let host = host(window, cx).unwrap_or_else(|| {
            let host = cx.new(|_| ModalHost {
                open: None,
                initial_focus: true,
            });
            cx.default_global::<ModalStates>()
                .0
                .insert(window_id, host.clone());
            host
        });
        let focus = cx.focus_handle();
        self.focus = Some(focus.clone());
        self.previous_focus = window.focused(cx).map(|handle| handle.downgrade());
        host.update(cx, |host, cx| {
            host.open = Some(self);
            host.initial_focus = true;
            cx.notify();
        });
        window.focus(&focus, cx);
        cx.refresh_windows();
    }
}

#[derive(Default)]
struct ModalStates(HashMap<gpui::WindowId, Entity<ModalHost>>);
impl Global for ModalStates {}

fn host(window: &Window, cx: &App) -> Option<Entity<ModalHost>> {
    cx.try_global::<ModalStates>()?
        .0
        .get(&window.window_handle().window_id())
        .cloned()
}

pub fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("escape", Cancel, Some(CONTEXT)),
        KeyBinding::new("enter", Confirm { secondary: false }, Some(CONTEXT)),
    ]);
}

pub fn is_open(window: &Window, cx: &App) -> bool {
    host(window, cx).is_some_and(|host| host.read(cx).open.is_some())
}

pub fn close(window: &mut Window, cx: &mut App) {
    if let Some(host) = host(window, cx) {
        host.update(cx, |host, cx| host.finish(window, cx));
    }
}

pub fn layer(window: &Window, cx: &mut App) -> Option<AnyElement> {
    host(window, cx)?.read(cx).open.as_ref()?;
    Some(host(window, cx)?.into_any_element())
}

struct ModalHost {
    open: Option<Modal>,
    initial_focus: bool,
}

impl ModalHost {
    fn finish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = self.open.take() else {
            return;
        };
        if open
            .focus
            .as_ref()
            .is_some_and(|focus| focus.contains_focused(window, cx))
            && let Some(previous) = open
                .previous_focus
                .as_ref()
                .and_then(WeakFocusHandle::upgrade)
            && previous.is_rendered(window)
        {
            window.focus(&previous, cx);
        }
        if let Some(close) = open.on_close.as_ref() {
            close(window, cx);
        }
        cx.notify();
        cx.refresh_windows();
    }

    fn confirm(&mut self, confirm: &Confirm, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = self.open.clone() else {
            return;
        };
        if open
            .on_ok
            .as_ref()
            .is_none_or(|handler| handler(confirm, window, cx))
        {
            self.finish(window, cx);
        }
    }

    fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = self.open.clone() else {
            return;
        };
        if open
            .on_cancel
            .as_ref()
            .is_none_or(|handler| handler(window, cx))
        {
            self.finish(window, cx);
        }
    }
    fn focus_first_control(&mut self, open: &Modal, window: &mut Window, cx: &mut Context<Self>) {
        if !self.initial_focus {
            return;
        }
        self.initial_focus = false;
        let Some(focus) = open.focus.clone() else {
            return;
        };
        window.defer(cx, move |window, cx| {
            if !focus.is_focused(window) {
                return;
            }
            let mut visited = Vec::new();
            window.focus_next(cx);
            while !focus.contains_focused(window, cx) {
                let current = window.focused(cx);
                if visited.contains(&current) {
                    focus.focus(window, cx);
                    break;
                }
                visited.push(current);
                window.focus_next(cx);
            }
        });
    }
}

impl Render for ModalHost {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(open) = self.open.clone() else {
            return div().into_any_element();
        };
        self.focus_first_control(&open, window, cx);
        let theme = cx.theme().clone();
        let mut slot = |slot: &Option<Slot>, header| {
            slot.as_ref()
                .map(|slot| render_slot(slot, header, window, cx))
        };
        let header = slot(&open.header, true);
        let description = slot(&open.description, false);
        let body = slot(&open.body, false);
        let footer = slot(&open.footer, false);
        let Some(focus) = open.focus.clone() else {
            return div().into_any_element();
        };
        let dismiss_backdrop = open.backdrop_dismiss;
        let card = div()
            .id("modal-card")
            .flex()
            .flex_col()
            .w(px(open.width.unwrap_or(448.)))
            .max_w_full()
            .gap(px(space(SpaceStep::Sm, cx)))
            .p(px(space(SpaceStep::Lg, cx)))
            .bg(theme.background)
            .border_1()
            .border_color(theme.border)
            .rounded(theme.radius_lg)
            .shadow(super::popover::elevation(cx))
            .text_color(theme.foreground)
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .children(header)
            .children(description)
            .children(body)
            .children(footer)
            .ui_container();
        div()
            .id("modal")
            .absolute()
            .inset_0()
            .occlude()
            .role(Role::Dialog)
            .a11y_synthetic_children(|builder| builder.parent_node().set_modal())
            .key_context(CONTEXT)
            .on_action(cx.listener(|this, _: &Cancel, window, cx| this.cancel(window, cx)))
            .on_action(cx.listener(|this, confirm: &Confirm, window, cx| {
                this.confirm(confirm, window, cx);
            }))
            .child(
                div()
                    .id("modal-scrim")
                    .absolute()
                    .inset_0()
                    .bg(scrim(cx))
                    .occlude()
                    .when(dismiss_backdrop, |scrim| {
                        scrim.on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                cx.stop_propagation();
                                this.cancel(window, cx);
                            }),
                        )
                    })
                    .ui_container(),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .px(px(space(SpaceStep::Lg, cx)))
                    .py(px(space(SpaceStep::Lg, cx)))
                    .child(card),
            )
            .focus_trap(ElementId::Name("modal-focus-trap".into()), &focus)
            .into_any_element()
    }
}
