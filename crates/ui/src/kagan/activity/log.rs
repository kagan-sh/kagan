//! The activity log: a flat list, newest first, one row per thing that happened.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, div, px,
};

use super::{CONTEXT, Entry, VISIBLE, What};
use crate::design::{self, SpaceStep, TypeScale as _, fixed, radius, space};
use crate::kagan::Kagan;
use crate::theme::Tone;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;
use kg_domain::Timestamp;

/// What a row says happened, in words a reader needs no key to read.
pub(super) fn event_text(what: &What) -> String {
    match what {
        What::Finished => "Finished".to_owned(),
        What::Stopped => "Stopped".to_owned(),
        What::NeedsYou => "Needs you".to_owned(),
        What::Failed(reason) => format!("Failed: {reason}"),
        What::Installed => "Installed".to_owned(),
        What::Command => "Ran a command".to_owned(),
        What::Paused(reason) => format!("Paused: {reason}"),
    }
}

fn tone(what: &What) -> Tone {
    match what {
        What::Finished | What::Installed => Tone::Done,
        What::Stopped => Tone::Ended,
        What::NeedsYou => Tone::Needs,
        What::Failed(_) => Tone::Failed,
        What::Command | What::Paused(_) => Tone::Idle,
    }
}

/// How long ago a row happened, at reading distance: `now` up to five seconds, then the unit.
pub(super) fn when(at: Timestamp, now: Timestamp) -> String {
    let seconds = (now.0 - at.0).max(0) / 1000;
    match seconds {
        0..=4 => "now".to_owned(),
        5..=59 => format!("{seconds}s"),
        60..=3599 => format!("{}m", seconds / 60),
        3600..=86_399 => format!("{}h", seconds / 3600),
        _ => format!("{}d", seconds / 86_400),
    }
}

pub(in crate::kagan) fn card(
    entries: &[Entry],
    no_wait: Timestamp,
    scroll: &gpui_kit::ScrollHandle,
    kagan: &WeakEntity<Kagan>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let rows: Vec<AnyElement> = if entries.is_empty() {
        vec![
            div()
                .id("activity-empty")
                .aria_label("Nothing has happened yet.")
                .ui_container()
                .px(px(space(SpaceStep::Sm, cx)))
                .py(px(space(SpaceStep::Xs, cx)))
                .type_caption(cx)
                .text_color(cx.theme().muted_foreground)
                .child("Nothing has happened yet.")
                .into_any_element(),
        ]
    } else {
        entries
            .iter()
            .map(|entry| row(entry, no_wait, kagan, window, cx))
            .collect()
    };
    let border = cx.theme().border;
    let muted = cx.theme().muted_foreground;
    // Eight whole rows at most, then the list scrolls: the rows never shrink to fit.
    #[expect(
        clippy::cast_precision_loss,
        reason = "a row count clamped to eight is exact in f32"
    )]
    let shown = entries.len().clamp(1, VISIBLE) as f32;
    let list = v_flex()
        .id("activity-scroll")
        .ui_container()
        .h(px(shown * super::ROW))
        .flex_shrink_0()
        .overflow_y_scroll()
        .track_scroll(scroll)
        .children(rows);
    design::popover::card(
        "activity-log",
        design::popover::Width::At(design::popover::LOG),
        cx,
    )
    .ui_container()
    .key_context(CONTEXT)
    .flex()
    .flex_col()
    .child(list)
    .child(
        h_flex()
            .id("activity-foot-row")
            .items_center()
            .justify_between()
            .mt(px(space(SpaceStep::Xs, cx)))
            .pt(px(space(SpaceStep::Xs, cx)))
            .px(px(space(SpaceStep::Sm, cx)))
            .border_t_1()
            .border_color(border)
            .child(
                div()
                    .type_caption(cx)
                    .text_color(muted)
                    .child("Escape closes"),
            )
            .child(crate::kagan::controls::control(
                "activity-clear",
                Facts {
                    role: gpui_kit::Role::Button,
                    ..Facts::button("Clear")
                },
                Button::new("activity-clear-button")
                    .small()
                    .ghost()
                    .accessibility_label("Clear")
                    .child(design::control_label("Clear", cx))
                    .on_click({
                        let kagan = kagan.clone();
                        move |_, _, cx| {
                            _ = kagan.update(cx, Kagan::clear_log);
                        }
                    }),
            )),
    )
    .into_any_element()
}

fn row(
    entry: &Entry,
    no_wait: Timestamp,
    kagan: &WeakEntity<Kagan>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let seq = entry.seq;
    let title = entry.title().to_owned();
    let tip = SharedString::from(title.clone());
    let event = event_text(&entry.what);
    let event_tip = SharedString::from(event.clone());
    let mark = tone(&entry.what);
    let focus = crate::kagan::tab_stop(
        window,
        cx,
        ElementId::Name(format!("activity-row-{seq}-focus").into()),
    );
    let hover = cx.theme().list_hover;
    let ink_ring = cx.theme().ring;
    let weak = kagan.clone();
    let thread = entry.thread().cloned();
    let open = move |window: &mut Window, cx: &mut gpui_kit::App| {
        let Some(id) = thread.clone() else {
            return;
        };
        _ = weak.update(cx, |kagan, cx| kagan.open_activity(&id, window, cx));
    };
    h_flex()
        .id(ElementId::Name(format!("activity-row-{seq}").into()))
        .ui_observe_as(Facts {
            focus: Some(focus.clone()),
            value: Some(field(&entry.what)),
            ..Facts::button(title.clone())
        })
        .h(px(super::ROW))
        .w_full()
        .min_w_0()
        .flex_shrink_0()
        .items_center()
        .gap(px(space(SpaceStep::Sm, cx)))
        .px(px(space(SpaceStep::Sm, cx)))
        .rounded(px(radius(cx)))
        .track_focus(&focus)
        .tab_stop(true)
        .hover(move |line| line.bg(hover))
        .focus_visible(move |line| line.border_1().border_color(ink_ring))
        .on_click({
            let open = open.clone();
            move |_, window, cx| open(window, cx)
        })
        .on_key_down(move |event: &gpui_kit::KeyDownEvent, window, cx| {
            if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                open(window, cx);
            }
        })
        .child(mark_slot(seq, mark, cx))
        .child(
            div()
                .id(ElementId::Name(format!("activity-row-{seq}-title").into()))
                .ui_container()
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .flex_1()
                .min_w_0()
                .text_ellipsis()
                .type_body(cx)
                .child(title),
        )
        .child(
            div()
                .id(ElementId::Name(format!("activity-row-{seq}-event").into()))
                .aria_label(event.clone())
                .ui_container()
                .min_w_0()
                .max_w(gpui_kit::relative(0.6))
                .text_ellipsis()
                .tooltip(move |window, cx| Tooltip::new(event_tip.clone()).build(window, cx))
                .type_body(cx)
                .text_color(cx.theme().muted_foreground)
                .child(event),
        )
        .child(
            div()
                .id(ElementId::Name(format!("activity-row-{seq}-time").into()))
                .aria_label(when(entry.at, no_wait))
                .ui_container()
                .flex_none()
                .font_family(cx.theme().mono_font_family.clone())
                .type_caption(cx)
                .text_color(cx.theme().muted_foreground)
                .child(when(entry.at, no_wait)),
        )
        .into_any_element()
}

// What a row reports as its value, so the list reads without colour.
fn field(what: &What) -> SharedString {
    match what {
        What::Finished => "finished".into(),
        What::Stopped => "stopped".into(),
        What::NeedsYou => "needs you".into(),
        What::Failed(_) => "failed".into(),
        What::Installed => "installed".into(),
        What::Command => "ran a command".into(),
        What::Paused(_) => "paused".into(),
    }
}

fn mark_slot(seq: u64, mark: Tone, cx: &gpui_kit::App) -> AnyElement {
    let word = mark.word();
    div()
        .id(ElementId::Name(format!("activity-row-{seq}-mark").into()))
        .size(px(fixed::MARK_SLOT))
        .flex()
        .flex_shrink_0()
        .justify_center()
        .items_center()
        .aria_label(word)
        .tooltip(move |window, cx| Tooltip::new(word).build(window, cx))
        .child(mark.mark(cx))
        .into_any_element()
}
