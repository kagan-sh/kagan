use std::time::Duration;

use super::Kagan;
use super::controls;
use super::screen::Center;
use crate::theme::{SpaceStep, TypeScale as _, space};

use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;
use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, App, ClickEvent, Context, ElementId, FocusHandle,
    InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, ease_in_out, px,
};
use kg_domain::ThreadId;
use kg_plugins::RunCommand;

pub(super) const CONTEXT: &str = "Toast";

/// Where the toast stack is measured from: its own center (no layer) or the window root (above a
/// layer's scrim).
#[derive(Clone, Copy)]
pub(super) enum Anchor {
    Center,
    Window,
}
const MAX: usize = 3;
// A toast is content-sized up to this width, and stays inside the visible centre.
const MAX_WIDTH: f32 = 380.;
const PLAIN: Duration = Duration::from_secs(5);
const UNDO: Duration = Duration::from_secs(10);
const ACTION: Duration = Duration::from_secs(8);
const SETTLE: Duration = Duration::from_millis(140);

// A thread draws no band; an overlay screen's band is only known after its frame paints.
enum Band {
    Thread,
    Unmeasured,
    Measured(f32),
}

// The page the stack lands on: the widest card, and the room a drawer drawn over the page takes.
struct Place {
    width: f32,
    covered: f32,
}

#[derive(Clone)]
pub(super) struct Toast {
    pub(super) message: SharedString,
    pub(super) action: Option<ToastCommand>,
    pub(super) undo: Vec<ThreadId>,
}

impl Toast {
    pub(super) fn said(message: String) -> Self {
        Self {
            message: message.into(),
            action: None,
            undo: Vec::new(),
        }
    }
}

#[derive(Clone)]
struct ShownToast {
    toast: Toast,
    id: u64,
    timer: u64,
    timeout: Duration,
    hovered: bool,
}

#[derive(Clone)]
pub(super) struct ToastCommand {
    pub(super) plugin: kg_domain::PluginId,
    pub(super) command: String,
    pub(super) label: SharedString,
}

pub(super) struct Toasts {
    shown: Vec<ShownToast>,
    seq: u64,
    focus: FocusHandle,
    back: Option<FocusHandle>,
    focused: bool,
    visible: bool,
    // None while the current screen's band has not painted: the stack waits for the frame that
    // measures it instead of reusing the previous screen's top.
    top: Option<f32>,
    watch: Vec<Subscription>,
}

impl Toasts {
    pub(super) fn new(focus: FocusHandle) -> Self {
        Self {
            shown: Vec::new(),
            seq: 0,
            focus,
            back: None,
            focused: false,
            visible: false,
            top: None,
            watch: Vec::new(),
        }
    }

    pub(super) fn watch(&mut self, window: &mut Window, cx: &mut Context<Kagan>) {
        let focus = self.focus.clone();
        self.watch = vec![
            cx.on_focus_in(&focus, window, |this, _, _| this.pause_toasts()),
            cx.on_focus_out(&focus, window, |this, _, _, cx| this.resume_toasts(cx)),
        ];
    }

    pub(super) fn holds_undo(&self) -> bool {
        self.shown.iter().any(|shown| !shown.toast.undo.is_empty())
    }
}

impl Kagan {
    // A key with nothing to act on says why, so a person never wonders whether it was heard.
    pub(super) fn say(&mut self, message: &'static str, cx: &mut Context<Self>) {
        self.show_toast(Toast::said(message.to_owned()), cx);
    }

    pub(super) fn show_toast(&mut self, toast: Toast, cx: &mut Context<Self>) {
        let id = self.toasts.seq.wrapping_add(1);
        self.toasts.seq = id;
        let timeout = if toast.action.is_some() {
            ACTION
        } else if toast.undo.is_empty() {
            PLAIN
        } else {
            UNDO
        };
        self.toasts.shown.insert(
            0,
            ShownToast {
                toast,
                id,
                timer: 0,
                timeout,
                hovered: false,
            },
        );
        self.toasts.shown.truncate(MAX);
        self.arm_toast(id, cx);
        cx.notify();
    }

    // A timer belongs to one toast and one arming of it: a pause bumps the number, so the task that
    // was waiting finds the toast changed and leaves it alone.
    fn arm_toast(&mut self, id: u64, cx: &mut Context<Self>) {
        if !self.toasts.visible || self.toasts.focused {
            return;
        }
        let Some(index) = self.toasts.shown.iter().position(|toast| toast.id == id) else {
            return;
        };
        if self.toasts.shown[index].hovered {
            return;
        }
        let shown = &mut self.toasts.shown[index];
        shown.timer = shown.timer.wrapping_add(1);
        let timer = shown.timer;
        let wait = shown.timeout;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            _ = this.update(cx, |this, cx| {
                let before = this.toasts.shown.len();
                this.toasts
                    .shown
                    .retain(|toast| toast.id != id || toast.timer != timer);
                if before != this.toasts.shown.len() {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn hover_toast(&mut self, id: u64, hovered: bool, cx: &mut Context<Self>) {
        let Some(index) = self.toasts.shown.iter().position(|toast| toast.id == id) else {
            return;
        };
        if self.toasts.shown[index].hovered == hovered {
            return;
        }
        self.toasts.shown[index].hovered = hovered;
        if hovered {
            self.toasts.shown[index].timer = self.toasts.shown[index].timer.wrapping_add(1);
        } else {
            self.arm_toast(id, cx);
        }
    }

    fn pause_toasts(&mut self) {
        self.toasts.focused = true;
        for toast in &mut self.toasts.shown {
            toast.timer = toast.timer.wrapping_add(1);
        }
    }

    fn resume_toasts(&mut self, cx: &mut Context<Self>) {
        self.toasts.focused = false;
        self.toasts.back = None;
        self.arm_shown(cx);
    }

    // A card under the pointer keeps its clock; every other one waits again.
    fn arm_shown(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<u64> = self
            .toasts
            .shown
            .iter()
            .filter(|toast| !toast.hovered)
            .map(|toast| toast.id)
            .collect();
        for id in ids {
            self.arm_toast(id, cx);
        }
    }

    // The screen the toast would cover holds a control: the stack waits, and its clock stops.
    pub(super) fn set_toasts_visible(
        &mut self,
        visible: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        // Read from the stack every frame: an inactive window withholds the focus-out event, so a
        // hold left to the listener alone would keep every later toast from ever being armed.
        let focused = self.toasts.focus.contains_focused(window, cx);
        let released = self.toasts.focused && !focused;
        self.toasts.focused = focused;
        if self.toasts.visible != visible {
            self.toasts.visible = visible;
            if visible {
                self.arm_shown(cx);
            } else {
                for toast in &mut self.toasts.shown {
                    toast.timer = toast.timer.wrapping_add(1);
                }
            }
        } else if released && visible {
            self.arm_shown(cx);
        }
    }

    fn close_toast(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let held = self.toasts.focus.contains_focused(window, cx);
        self.toasts.shown.retain(|toast| toast.id != id);
        if held {
            let back = self
                .toasts
                .back
                .take()
                .unwrap_or_else(|| self.focus.clone());
            window.focus(&back, cx);
        }
        cx.notify();
    }

    pub(super) fn focus_latest_toast(
        &mut self,
        _: &super::FocusLatestToast,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.toasts.shown.is_empty() {
            self.show_toast(Toast::said("No toast to focus.".into()), cx);
            return;
        }
        self.toasts.back = window.focused(cx);
        self.pause_toasts();
        window.focus(&self.toasts.focus, cx);
        cx.notify();
    }

    pub(super) fn dismiss_toast(
        &mut self,
        _: &super::DismissToast,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(id) = self.toasts.shown.first().map(|toast| toast.id) {
            self.close_toast(id, window, cx);
        }
    }

    // Where the stack starts on this screen, from the band the frame that last painted measured. A
    // header that wraps (Skills at a narrow center) or gains a row (a review's file bar) moves the
    // stack with it instead of being mirrored by a formula here.
    fn band(&self, window: &Window) -> Band {
        let names: Option<&[&str]> = match self.screen.current() {
            Center::Work(_) => None,
            Center::Settings => Some(&["settings-close"]),
            Center::Archived(_) => Some(&[
                "archived-close",
                "archived-search",
                "archived-note",
                // The empty page draws neither search nor note; its one sentence is what the
                // corner holds, so the stack starts below it.
                "archived-empty",
            ]),
            Center::Review(_) => Some(&[
                "review-close",
                "review-file-bar",
                "review-tree-bar",
                "review-search",
            ]),
            Center::Page(_) => Some(&["surface-close"]),
            Center::Project(_) => Some(&["project-settings-close"]),
            Center::Skills(_) => Some(&["skills-new", "skills-search", "skills-ask"]),
            Center::Automations(_) => Some(&["automation-new", "automations-close"]),
            Center::Design(_) => Some(&["design-close"]),
        };
        let Some(names) = names else {
            return Band::Thread;
        };
        names
            .iter()
            .filter_map(|name| crate::ui_registry::bounds(window, name))
            .map(|edge| edge.bottom().as_f32())
            .reduce(f32::max)
            .map_or(Band::Unmeasured, Band::Measured)
    }

    fn toast_top(&self, window: &Window, cx: &App) -> Option<f32> {
        match self.band(window) {
            Band::Thread => Some(space(SpaceStep::Lg, cx)),
            Band::Unmeasured => None,
            Band::Measured(bottom) => {
                let center = crate::ui_registry::bounds(window, "center")?;
                Some((bottom - center.origin.y.as_f32()).max(0.) + space(SpaceStep::Sm, cx))
            }
        }
    }

    // The band is read after the frame that drew it: a render reads the registry from the paint
    // before it, and a notify made during a draw does not ask for another frame. The deferred read
    // notifies only when the top moved, so the stack settles in the frame after the change.
    pub(super) fn place_toasts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.toasts.visible || self.toasts.shown.is_empty() {
            return;
        }
        let kagan = cx.entity();
        window.defer(cx, move |window, cx| {
            kagan.update(cx, |this, cx| this.measure_toasts(window, cx));
        });
    }

    fn measure_toasts(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !self.toasts.visible || self.toasts.shown.is_empty() {
            return;
        }
        let top = self.toast_top(window, cx);
        if self.toasts.top != top {
            self.toasts.top = top;
            cx.notify();
        }
    }

    // The page a toast lands on: the card's width, and the width of a drawer drawn over the
    // page. One helper answers both, so the card and the room it keeps clear cannot drift.
    fn place(&self, window: &Window, cx: &App) -> Place {
        let centre = crate::ui_registry::bounds(window, "center").map_or_else(
            || f32::from(window.viewport_size().width),
            |bounds| f32::from(bounds.size.width),
        );
        // A drawer drawn over the page owns the page's right edge, 8 points in from it.
        let covered = if self.drawer_over_page() {
            super::right::WIDTH + crate::design::fixed::PAGE_INSET
        } else {
            0.
        };
        Place {
            width: fitted_width(centre, covered, space(SpaceStep::Lg, cx)),
            covered,
        }
    }

    pub(super) fn render_toasts(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
        anchor: Anchor,
    ) -> Option<AnyElement> {
        if !self.toasts.visible || self.toasts.shown.is_empty() {
            return None;
        }
        let top = self.toasts.top?;
        let place = self.place(window, cx);
        let ring =
            self.toasts.focus.contains_focused(window, cx) && window.last_input_was_keyboard();
        let toasts = self.toasts.shown.clone();
        let focus = self.toasts.focus.clone();
        let cards: Vec<AnyElement> = toasts
            .iter()
            .enumerate()
            .map(|(index, toast)| Self::render_toast(toast, index == 0, ring, place.width, cx))
            .collect();
        let inset = space(SpaceStep::Lg, cx);
        let (top, right) = match anchor {
            Anchor::Center => (px(top), px(inset + place.covered)),
            Anchor::Window => {
                // Anchored to the center's corner from the window root, above the layer.
                let center = crate::ui_registry::bounds(window, "center")?;
                (
                    center.origin.y + px(top),
                    px(f32::from(window.viewport_size().width)
                        - f32::from(center.origin.x + center.size.width)
                        + inset
                        + place.covered),
                )
            }
        };
        Some(
            v_flex()
                .id("toast-stack")
                .absolute()
                .top(top)
                .right(right)
                .max_w(px(place.width))
                .gap(px(space(SpaceStep::Sm, cx)))
                .track_focus(&self.toasts.focus)
                .key_context(CONTEXT)
                .on_action(cx.listener(Self::dismiss_toast))
                .children(cards)
                .ui_report_as(Facts {
                    role: gpui_kit::Role::Group,
                    focus: Some(focus),
                    ..Facts::button("Toasts")
                })
                .into_any_element(),
        )
    }

    fn render_toast(
        shown: &ShownToast,
        newest: bool,
        ring: bool,
        width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Toast {
            message,
            action,
            undo,
        } = &shown.toast;
        let id = shown.id;
        let name = |base: &str| toast_id(base, newest, id);
        let shown_message = message.clone();
        let undo = (!undo.is_empty()).then(|| {
            let ids = undo.clone();
            toast_button(
                &name("toast-undo"),
                "Undo".into(),
                cx.listener(move |this, _, window, cx| {
                    this.close_toast(id, window, cx);
                    this.undo_archive(ids.clone(), window, cx);
                }),
            )
        });
        let action = action.clone().map(|action| {
            let run = RunCommand::new(action.plugin.clone(), action.command.clone());
            toast_button(
                &name("toast-action"),
                action.label.clone(),
                move |_, window, cx| {
                    window.dispatch_action(Box::new(run.clone()), cx);
                },
            )
        });
        let close = controls::control(
            name("toast-dismiss"),
            Facts::button("Dismiss"),
            Button::new(SharedString::from(format!(
                "{}-control",
                name("toast-dismiss")
            )))
            .small()
            .ghost()
            .icon(IconName::Close)
            .accessibility_label("Dismiss")
            .tooltip("Dismiss")
            .on_click(cx.listener(move |this, _, window, cx| this.close_toast(id, window, cx))),
        );
        let card = h_flex()
            .id(name("toast"))
            .ui_container()
            .items_center()
            .max_w(px(width))
            .min_w_0()
            .gap(px(space(SpaceStep::Sm, cx)))
            .px(px(space(SpaceStep::Md, cx)))
            .py(px(space(SpaceStep::Sm, cx)))
            .bg(cx.theme().popover)
            .border_1()
            .border_color(if ring {
                cx.theme().ring
            } else {
                cx.theme().border
            })
            .rounded(cx.theme().radius)
            .type_body(cx)
            .text_color(cx.theme().foreground)
            .on_hover(cx.listener(move |this, hovered, _, cx| this.hover_toast(id, *hovered, cx)))
            .child(
                div()
                    .id(name("toast-message"))
                    .flex_initial()
                    .min_w_0()
                    // Two lines keep the card small; a longer message ends in an ellipsis with its
                    // whole text in the tooltip, so a cut never reads as a typo.
                    .line_clamp(2)
                    .text_ellipsis()
                    .tooltip({
                        let text = shown_message.clone();
                        move |window, cx| Tooltip::new(text.clone()).build(window, cx)
                    })
                    .role(gpui_kit::Role::Status)
                    .aria_label(shown_message.clone())
                    .child(shown_message.clone())
                    .ui_observe_as(Facts {
                        role: gpui_kit::Role::Status,
                        value: Some(shown_message),
                        ..Facts::button(message.clone())
                    }),
            )
            .children(undo)
            .children(action)
            .child(close);
        if cx.reduce_motion() {
            return card.into_any_element();
        }
        card.with_animation(
            ElementId::NamedInteger("toast-in".into(), id),
            Animation::new(SETTLE).with_easing(ease_in_out),
            |card, delta| card.mt(px(4. * (1. - delta))),
        )
        .into_any_element()
    }
}

// The card takes the page left between its 16-point insets and a drawer drawn over it, up to 380.
fn fitted_width(centre: f32, covered: f32, inset: f32) -> f32 {
    (centre - covered - 2. * inset).min(MAX_WIDTH)
}

fn toast_id(base: &str, newest: bool, id: u64) -> SharedString {
    if newest {
        base.to_owned().into()
    } else {
        format!("{base}-{id}").into()
    }
}

pub(super) fn toast_button(
    id: &str,
    label: SharedString,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    controls::control(
        ElementId::Name(id.to_owned().into()),
        Facts::button(label.clone()),
        Button::new(SharedString::from(format!("{id}-control")))
            .small()
            .ghost()
            .label(label)
            .on_click(on_click),
    )
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{MAX_WIDTH, fitted_width};

    #[test]
    fn a_toast_stays_inside_the_visible_centre() {
        assert_eq!(fitted_width(1400., 0., 16.), MAX_WIDTH);
        assert_eq!(fitted_width(300., 0., 16.), 268.);
        // What the reported window had: a 632-point centre under a 280-point drawer and its 8-point
        // gap leaves 312.
        assert_eq!(fitted_width(632., 288., 16.), 312.);
    }
}
