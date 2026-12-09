//! The meridian's field: the aim band, the hairline, the ticks and the bar that follows the scroll.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{
    AnyElement, App, Bounds, Context, ElementId, InteractiveElement as _, IntoElement,
    KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, ParentElement as _, Pixels,
    SharedString, StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, canvas, div,
    px,
};

use super::super::part::MessageMark;
use super::{ChatView, Plot, share};
use crate::design::{Diamond, SpaceStep, fixed, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

pub(super) fn render(
    chat: &ChatView,
    weak: &WeakEntity<ChatView>,
    plots: &[Plot<'_>],
    active: Option<u64>,
    span: f32,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> AnyElement {
    let inset = space(SpaceStep::Sm, cx);
    let focus = chat.meridian.focus.clone();
    let focused = focus.is_focused(window);
    let line = if focused {
        cx.theme().foreground
    } else {
        cx.theme().border
    };
    let mut band = div()
        .id("chat-meridian")
        .ui_observe_as(Facts {
            value: Some(SharedString::from(format!("{} marks", plots.len()))),
            focus: Some(focus.clone()),
            ..Facts::button("Messages in this thread")
        })
        .absolute()
        .top_0()
        .bottom_0()
        .right(px(fixed::MERIDIAN_AIM))
        .w(px(fixed::MERIDIAN_BAND))
        .track_focus(&focus)
        .cursor_pointer()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, window, cx| window.focus(&this.meridian.focus, cx)),
        )
        .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
            let key = event.keystroke.key.as_str();
            if event.keystroke.modifiers.alt {
                match key {
                    "down" => this.meridian_step_prompt(true, cx),
                    "up" => this.meridian_step_prompt(false, cx),
                    _ => return,
                }
                cx.stop_propagation();
                return;
            }
            match key {
                "enter" | "down" | "up" => {
                    this.meridian_open(window, cx);
                    cx.stop_propagation();
                }
                "escape" => {
                    this.meridian_escape(window, cx);
                    cx.stop_propagation();
                }
                _ => {}
            }
        }))
        .child(
            div()
                .id("chat-meridian-line")
                .ui_container()
                .absolute()
                .top(px(inset))
                .bottom(px(inset))
                .right(px(fixed::MERIDIAN_INSET - fixed::MERIDIAN_AIM))
                .w(px(fixed::HAIRLINE))
                .bg(line),
        );
    for plot in plots {
        band = band.child(tick(plot, inset, active, weak, cx));
    }
    div()
        .absolute()
        .inset_0()
        .child(band)
        .child(bar(
            chat,
            &chat.transcript.messages,
            active,
            inset,
            span,
            cx,
        ))
        .into_any_element()
}

fn tick(
    plot: &Plot<'_>,
    inset: f32,
    active: Option<u64>,
    weak: &WeakEntity<ChatView>,
    cx: &App,
) -> AnyElement {
    let count = plot.count;
    let label: SharedString = if count == 1 {
        plot.first.line.clone()
    } else {
        format!("{count} messages").into()
    };
    let key = plot.first.key;
    let top = inset + plot.top - (fixed::MERIDIAN_GAP - fixed::MERIDIAN_TICK) / 2.;
    let picked = active == Some(key);
    let weak = weak.clone();
    let tooltip = label.clone();
    let hit = label.clone();
    div()
        .id(ElementId::Name(
            format!("chat-meridian-tick-band-{key}").into(),
        ))
        .ui_container()
        .absolute()
        .top(px(top))
        .left_0()
        .w(px(fixed::MERIDIAN_BAND))
        .h(px(fixed::MERIDIAN_GAP))
        .cursor_pointer()
        .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
        .on_click(move |_, window, cx| {
            _ = weak.update(cx, |this, cx| this.meridian_jump(key, window, cx));
        })
        .child(
            div()
                .id(ElementId::Name(format!("chat-meridian-tick-{key}").into()))
                .ui_observe_as(Facts {
                    selected: Some(picked),
                    ..Facts::button(hit)
                })
                .absolute()
                .top(px((fixed::MERIDIAN_GAP - fixed::MERIDIAN_TICK) / 2.))
                .right(px(fixed::MERIDIAN_INSET
                    - fixed::MERIDIAN_AIM
                    - fixed::MERIDIAN_TICK / 2.))
                .child(Diamond::Ran.mark(fixed::MERIDIAN_TICK, cx)),
        )
        .into_any_element()
}

// The message in view is a short ink bar across the line; it moves with the scroll.
fn bar(
    chat: &ChatView,
    marks: &[MessageMark],
    active: Option<u64>,
    inset: f32,
    span: f32,
    cx: &App,
) -> AnyElement {
    let index = active
        .and_then(|key| marks.iter().find(|mark| mark.key == key))
        .map_or(0, |mark| mark.index);
    let top = inset
        + (span * share(index, chat.transcript.rows.len()))
            .min((span - fixed::MERIDIAN_GAP).max(0.));
    div()
        .id("chat-meridian-in-view")
        .ui_observe_as(Facts::label("Message in view", "in view"))
        .absolute()
        .top(px(top))
        .right(px(
            fixed::MERIDIAN_INSET - (fixed::MERIDIAN_BAR - fixed::HAIRLINE) / 2.
        ))
        .h(px(fixed::GAP_TIGHT))
        .w(px(fixed::MERIDIAN_BAR))
        .rounded(px(fixed::GAP_TIGHT / 2.))
        .bg(cx.theme().foreground)
        .into_any_element()
}

// The pointer is read over the margin's box, not from a hit box, so the kit's scroll bar keeps
// every press that belongs to it.
pub(super) fn pointer(weak: &WeakEntity<ChatView>) -> AnyElement {
    let pointer = weak.clone();
    canvas(
        |_, _, _| {},
        move |bounds: Bounds<Pixels>, (), window: &mut Window, _: &mut App| {
            let moved = pointer.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                if phase.bubble() {
                    _ = moved.update(cx, |view, cx| {
                        view.meridian_hover(event.position, bounds, window, cx);
                    });
                }
            });
            let pressed = pointer.clone();
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                if phase.bubble() && event.button == MouseButton::Left {
                    _ = pressed.update(cx, |view, cx| {
                        view.meridian_pressed(event.position, bounds, window, cx);
                    });
                }
            });
        },
    )
    .absolute()
    .top_0()
    .bottom_0()
    .right_0()
    .w_full()
    .into_any_element()
}
