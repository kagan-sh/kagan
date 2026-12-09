use gpui_kit::{App, Context, Pixels, Window, px};

use crate::design::fixed::PAGE_INSET;
use crate::kagan::{Kagan, right};

use super::{CENTER_MIN, LEFT_RANGE, Layout, Panes, clamp_width, key, read, save, saved_or};

impl Kagan {
    pub(in crate::kagan) fn load_layout(cx: &mut Context<Self>) {
        let left_open = read::<bool>(&key(kg_domain::prefs::LEFT_SIDEBAR), cx);
        let left_width = read::<Pixels>(&key(kg_domain::prefs::LEFT_WIDTH), cx);
        let right_width = read::<Pixels>(&key(kg_domain::prefs::RIGHT_WIDTH), cx);
        let review_wrap = read::<bool>(&key(kg_domain::prefs::REVIEW_WRAP), cx);
        let review_split = read::<bool>(&key(kg_domain::prefs::REVIEW_SPLIT), cx);
        cx.spawn(async move |this, cx| {
            let defaults = Layout::default();
            let next = Layout {
                left_open: saved_or(left_open.await, defaults.left_open),
                left_width: clamp_width(
                    saved_or(left_width.await, defaults.left_width),
                    LEFT_RANGE,
                ),
                right_width: clamp_width(
                    saved_or(right_width.await, defaults.right_width),
                    right::WIDTH_RANGE,
                ),
                review: super::ReviewLayout {
                    wrap: saved_or(review_wrap.await, false),
                    split: saved_or(review_split.await, false),
                },
            };
            _ = this.update_in(cx, |this, window, cx| this.apply_layout(next, window, cx));
        })
        .detach();
    }

    fn apply_layout(&mut self, next: Layout, window: &mut Window, cx: &mut Context<Self>) {
        let was = self.layout;
        if next == was {
            return;
        }
        self.layout = next;
        self.supersede_surface();
        let held = self.panes;
        let list_held = self.sidebar.read(cx).holds_focus(window, cx);
        self.columns.update(cx, |state, cx| {
            if held.left && next.left_width != was.left_width {
                state.resize_panel(0, next.left_width, window, cx);
            }
        });
        self.sync_panels_keeping_widths(window, cx);
        if held.left && !self.panes.left && list_held {
            // The pane that held the keyboard is gone; the thread list's own door is not drawn.
            self.focus_work(window, cx);
        }
        cx.notify();
    }

    // A panel the sync just added is already sized by the columns group. Resizing it now reads stale
    // bounds, so restore widths only for panels that stayed.
    pub(in crate::kagan) fn sync_panels_keeping_widths(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let before = self.panes;
        self.sync_panels(cx);
        let kept = Panes {
            left: before.left && self.panes.left,
            right: before.right && self.panes.right,
        };
        self.restore_widths(kept, window, cx);
    }

    /// Whether the page drawn this frame has room for the drawer beside a 480 point work
    /// column. A drag moves the panel before its saved width is read, so this asks the panel.
    pub(in crate::kagan) fn visible_drawer_fits(&self, cx: &App) -> bool {
        let left = if self.panes.left {
            self.columns
                .read(cx)
                .sizes()
                .first()
                .copied()
                .map_or_else(|| f32::from(self.layout.left_width), f32::from)
        } else {
            0.
        };
        let page = f32::from(self.viewport) - left - PAGE_INSET * 2.;
        page >= CENTER_MIN + right::WIDTH + PAGE_INSET
    }

    /// Whether the drawer has room on the sky beside a 480 point work column.
    pub(in crate::kagan) fn drawer_fits(&self) -> bool {
        let room = (f32::from(self.viewport) - CENTER_MIN - PAGE_INSET * 2.).max(LEFT_RANGE.0);
        let left = if self.panes.left {
            f32::from(self.layout.left_width).min(room)
        } else {
            0.
        };
        let page = f32::from(self.viewport) - left - PAGE_INSET * 2.;
        page >= CENTER_MIN + right::WIDTH + PAGE_INSET
    }

    pub(in crate::kagan) fn room_panes(&self, left_open: bool, right_open: bool) -> Panes {
        let mut panes = Panes {
            left: left_open,
            right: right_open,
        };
        if panes.right && !self.drawer_fits() {
            panes.right = false;
        }
        if panes.left && f32::from(self.viewport) < LEFT_RANGE.0 + CENTER_MIN + PAGE_INSET * 2. - 8.
        {
            panes.left = false;
        }
        panes
    }

    pub(in crate::kagan) fn desired_panes(&self, cx: &App) -> Panes {
        if self.in_settings() {
            return Panes {
                left: false,
                right: false,
            };
        }
        self.room_panes(
            self.layout.left_open,
            self.right.open && self.has_right_content(cx) && self.screen.review().is_none(),
        )
    }

    pub(in crate::kagan) fn force_sidebar(
        &mut self,
        left: bool,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if left {
            let mut next = self.layout;
            if next.left_open == open {
                return;
            }
            next.left_open = open;
            if !self.slots.surface_hold {
                save(&key(kg_domain::prefs::LEFT_SIDEBAR), open, cx);
            }
            self.apply_layout(next, window, cx);
            return;
        }
        if self.right.open == open {
            return;
        }
        self.right.open = open;
        self.sync_panels(cx);
    }

    // Call only after the painted frame has kept the left sidebar's open state.
    pub(in crate::kagan) fn save_open_change(&self, before: Layout, cx: &mut App) {
        if self.layout.left_open != before.left_open {
            save(
                &key(kg_domain::prefs::LEFT_SIDEBAR),
                self.layout.left_open,
                cx,
            );
        }
    }

    pub(in crate::kagan) fn fit_to_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A drag is the person choosing a width. A restore while one runs takes the choice back
        // and resizes the panel, which finishes the drag, so the drag could never narrow it.
        if self.columns.read(cx).is_resizing() {
            return;
        }
        let changed = self.viewport != window.viewport_size().width;
        self.viewport = window.viewport_size().width;
        if self.desired_panes(cx) != self.panes {
            let list_held = self.sidebar.read(cx).holds_focus(window, cx);
            cx.defer_in(window, move |this, window, cx| {
                this.sync_panels(cx);
                if list_held && !this.panes.left {
                    this.focus_work(window, cx);
                }
                cx.defer_in(window, |this, window, cx| {
                    this.restore_widths(this.panes, window, cx);
                });
            });
            return;
        }
        if changed {
            let panes = self.panes;
            cx.defer_in(window, move |this, window, cx| {
                this.restore_widths(panes, window, cx);
            });
            return;
        }
        if !self.settling && self.needs_preferred(cx) {
            cx.defer_in(window, |this, window, cx| {
                this.restore_preferred(window, cx);
            });
        }
    }

    fn needs_preferred(&self, cx: &App) -> bool {
        if !self.panes.left {
            return false;
        }
        let want = self.layout.left_width;
        let Some(have) = self.columns.read(cx).sizes().first().copied() else {
            return false;
        };
        have + px(0.5) < want && self.side_fits(want)
    }

    pub(in crate::kagan) fn hold_resizes(&mut self, cx: &mut Context<Self>) {
        self.settling = true;
        cx.spawn(async |this, cx| {
            _ = this.update(cx, |this, _| this.settling = false);
        })
        .detach();
    }

    fn restore_preferred(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settling || !self.needs_preferred(cx) {
            return;
        }
        let want = self.layout.left_width;
        self.hold_resizes(cx);
        self.columns
            .update(cx, |state, cx| state.resize_panel(0, want, window, cx));
    }

    fn side_fits(&self, width: Pixels) -> bool {
        let right = if self.panes.right {
            right::WIDTH + PAGE_INSET
        } else {
            0.
        };
        f32::from(self.viewport) - CENTER_MIN - PAGE_INSET * 2. - right + 0.5 >= f32::from(width)
    }

    pub(super) fn chosen_width(&self, width: Pixels) -> bool {
        width + px(0.5) >= self.layout.left_width || self.side_fits(self.layout.left_width)
    }

    // Whether the window has hidden a sidebar the layout shows. Widths are not saved while it
    // has: the sidebar beside a hidden one takes its room, and that is not a width the person
    // chose.
    pub(in crate::kagan) fn hidden_by_width(&self) -> bool {
        self.room_panes(self.layout.left_open, self.right.open)
            != Panes {
                left: self.layout.left_open,
                right: self.right.open,
            }
    }
}
