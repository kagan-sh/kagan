use gpui::{Context, Window, px};

use crate::design::fixed::PAGE_INSET;
use crate::kagan::Kagan;
use crate::kagan::right::state::Fill;
use crate::kagan::screen::state::Side;

use super::{Panes, key, save};

pub(in crate::kagan) fn sync_panels(kagan: &mut Kagan, cx: &mut Context<Kagan>) {
    let want = kagan.desired_panes(cx);
    sync_to(kagan, want, cx);
}

pub(in crate::kagan) fn sync_to(kagan: &mut Kagan, want: Panes, cx: &mut Context<Kagan>) {
    if (want.right && kagan.screen.promote(Side::Right))
        || (want.left && kagan.screen.promote(Side::Left))
    {
        cx.notify();
    }
    let held = kagan.panes;
    if held == want {
        return;
    }
    kagan.panes = want;
    if !want.right {
        // Full screen ends with the drawer it filled, so the page comes back with it closed.
        kagan.right.fill = Fill::Column;
    }
    kagan.hide_browser(cx);
    let (left_width, right_width) = (kagan.left_fit(), kagan.right_fit() + px(PAGE_INSET));
    let seed_left = if !held.left && !held.right && want.left && want.right {
        let container = f32::from(kagan.columns.read(cx).container_size());
        let total = f32::from(left_width) + f32::from(right_width);
        if container > total + 1. {
            px(f32::from(left_width) * container / (container - f32::from(right_width)))
        } else {
            left_width
        }
    } else {
        left_width
    };
    kagan.columns.update(cx, |state, cx| {
        if held.right && !want.right && state.sizes().len() > held.drawer() {
            state.remove_panel(held.drawer(), cx);
        }
        if held.left && !want.left && !state.sizes().is_empty() {
            state.remove_panel(0, cx);
        }
        if want.left && !held.left {
            state.insert_panel(Some(seed_left), Some(0), cx);
        }
        if want.right && !held.right {
            state.insert_panel(Some(right_width), None, cx);
        }
    });
    cx.notify();
}

pub(in crate::kagan) fn restore_widths(
    kagan: &mut Kagan,
    kept: Panes,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) {
    if !kept.left && !kept.right {
        return;
    }
    // Restoring makes resize events that are not the person's choice, so they are ignored.
    kagan.hold_resizes(cx);
    let index = kagan.panes.drawer();
    let (left_width, right_width) = (kagan.left_fit(), kagan.right_fit() + px(PAGE_INSET));
    kagan.columns.update(cx, |state, cx| {
        if kept.left {
            state.resize_panel(0, left_width, window, cx);
        }
        if kept.right {
            state.resize_panel(index, right_width, window, cx);
        }
    });
}

pub(in crate::kagan) fn resized(kagan: &mut Kagan, cx: &mut Context<Kagan>) {
    if kagan.in_settings() || kagan.settling || kagan.hidden_by_width() {
        return;
    }
    let sizes = kagan.columns.read(cx).sizes().clone();
    let mut next = kagan.layout;
    if kagan.panes.left
        && let Some(width) = sizes.first().copied()
        && kagan.chosen_width(width)
    {
        next.left_width = width;
    }
    // A drawer width equal to its fit was set by the room, not chosen by the person.
    let fit = f32::from(kagan.right_fit());
    if kagan.panes.right
        && let Some(width) = sizes.get(kagan.panes.drawer()).copied()
        && (f32::from(width) - PAGE_INSET - fit).abs() > 0.5
    {
        next.right_width = width - px(PAGE_INSET);
    }
    if next.left_width != kagan.layout.left_width {
        save(&key(kg_domain::prefs::LEFT_WIDTH), next.left_width, cx);
    }
    if next.right_width != kagan.layout.right_width {
        save(&key(kg_domain::prefs::RIGHT_WIDTH), next.right_width, cx);
    }
    kagan.layout = next;
    sync_panels(kagan, cx);
    cx.notify();
}
