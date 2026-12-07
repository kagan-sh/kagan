use gpui_kit::{Context, Window};

use crate::kagan::Kagan;
use crate::kagan::screen::Side;

use super::{Panes, key, save};

impl Kagan {
    pub(in crate::kagan) fn sync_panels(&mut self, cx: &mut Context<Self>) {
        let want = self.desired_panes(cx);
        self.sync_to(want, cx);
    }

    pub(in crate::kagan) fn sync_to(&mut self, want: Panes, cx: &mut Context<Self>) {
        if (want.right && self.screen.promote(Side::Right))
            || (want.left && self.screen.promote(Side::Left))
        {
            cx.notify();
        }
        let held = self.panes;
        if held == want {
            return;
        }
        self.panes = want;
        self.hide_browser(cx);
        if held.left != want.left {
            let width = self.layout.left_width;
            self.columns.update(cx, |state, cx| {
                if held.left && !want.left && !state.sizes().is_empty() {
                    state.remove_panel(0, cx);
                }
                if want.left && !held.left {
                    state.insert_panel(Some(width), Some(0), cx);
                }
            });
        }
        cx.notify();
    }

    pub(in crate::kagan) fn restore_widths(
        &mut self,
        kept: Panes,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !kept.left {
            return;
        }
        // Restoring makes resize events that are not the person's choice, so they are ignored.
        self.hold_resizes(cx);
        let width = self.layout.left_width;
        self.columns
            .update(cx, |state, cx| state.resize_panel(0, width, window, cx));
    }

    pub(in crate::kagan) fn resized(&mut self, cx: &mut Context<Self>) {
        if self.in_settings() || self.settling || self.hidden_by_width() {
            return;
        }
        let sizes = self.columns.read(cx).sizes().clone();
        let mut next = self.layout;
        if self.panes.left
            && let Some(width) = sizes.first().copied()
            && self.chosen_width(width)
        {
            next.left_width = width;
        }
        if next.left_width != self.layout.left_width {
            save(&key(kg_domain::prefs::LEFT_WIDTH), next.left_width, cx);
        }
        self.layout = next;
        self.sync_panels(cx);
        cx.notify();
    }
}
