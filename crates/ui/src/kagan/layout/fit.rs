use gpui::{App, Context, Pixels, Window, px};

use crate::design::fixed::PAGE_INSET;
use crate::kagan::{Kagan, right};

use super::{
    CENTER_MIN, CENTER_PANEL_MIN, LEFT_RANGE, Layout, Panes, clamp_width, key, read, save, saved_or,
};

impl Kagan {
    pub(in crate::kagan) fn load_layout(cx: &mut Context<Self>) {
        super::presets::init(cx);
        let left_open = read::<bool>(&key(kg_domain::prefs::LEFT_SIDEBAR), cx);
        let left_width = read::<Pixels>(&key(kg_domain::prefs::LEFT_WIDTH), cx);
        let right_width = read::<Pixels>(&key(kg_domain::prefs::RIGHT_WIDTH), cx);
        let right_default_open = read::<bool>(kg_domain::prefs::DRAWER_DEFAULT_OPEN, cx);
        let compact_rows = read::<bool>(kg_domain::prefs::SIDEBAR_COMPACT_ROWS, cx);
        let activity_visible = read::<bool>(kg_domain::prefs::ACTIVITY_STRIP_VISIBLE, cx);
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
                preset: super::PresetLayout {
                    right_default_open: saved_or(
                        right_default_open.await,
                        defaults.preset.right_default_open,
                    ),
                    compact_rows: saved_or(compact_rows.await, defaults.preset.compact_rows),
                    activity_visible: saved_or(
                        activity_visible.await,
                        defaults.preset.activity_visible,
                    ),
                },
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
        crate::kagan::surface::ops::supersede_surface(self);
        super::presets::set_compact_rows(next.preset.compact_rows, cx);
        self.right.default_open = next.preset.right_default_open;
        if next.preset.right_default_open != was.preset.right_default_open {
            self.right.open = next.preset.right_default_open;
        }
        let held = self.panes;
        let list_held = self.sidebar.read(cx).holds_focus(window, cx);
        let left_width = self.left_fit();
        let right_width = self.right_fit() + px(PAGE_INSET);
        self.columns.update(cx, |state, cx| {
            if held.left && next.left_width != was.left_width {
                state.resize_panel(0, left_width, window, cx);
            }
            if held.right && next.right_width != was.right_width {
                state.resize_panel(held.drawer(), right_width, window, cx);
            }
        });
        self.sync_panels_keeping_widths(window, cx);
        if held.left && !self.panes.left && list_held {
            // The pane that held the keyboard is gone; the thread list's own door is not drawn.
            self.focus_after_list_hidden(window, cx);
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
        super::panels::sync_panels(self, cx);
        let kept = Panes {
            left: before.left && self.panes.left,
            right: before.right && self.panes.right,
        };
        super::panels::restore_widths(self, kept, window, cx);
    }

    // The drawer's own width: the width the person gave it, no wider than the room that leaves
    // the page its minimum. A drag moves the panel before its saved width is read, so while the
    // column is drawn this asks the panel.
    pub(in crate::kagan) fn drawer_width(&self, cx: &App) -> f32 {
        if self.panes.right
            && let Some(size) = self
                .columns
                .read(cx)
                .sizes()
                .get(self.panes.drawer())
                .copied()
        {
            return (f32::from(size) - PAGE_INSET).max(right::WIDTH_RANGE.0);
        }
        f32::from(self.right_fit())
    }

    pub(in crate::kagan) fn left_fit(&self) -> Pixels {
        let room = (f32::from(self.viewport) - CENTER_PANEL_MIN).max(LEFT_RANGE.0);
        px(f32::from(self.layout.left_width).min(room))
    }

    // The right sidebar narrows to the room it has, down to its minimum, before it hides.
    pub(in crate::kagan) fn right_fit(&self) -> Pixels {
        let left = if self.panes.left {
            f32::from(self.left_fit())
        } else {
            0.
        };
        let room = f32::from(self.viewport) - left - CENTER_PANEL_MIN - PAGE_INSET;
        px(f32::from(self.layout.right_width)
            .min(room)
            .max(right::WIDTH_RANGE.0))
    }

    pub(in crate::kagan) fn drawer_fits(&self) -> bool {
        let left = if self.panes.left {
            f32::from(self.left_fit())
        } else {
            0.
        };
        f32::from(self.viewport) - left - CENTER_PANEL_MIN - PAGE_INSET
            >= crate::design::geometry::shell::RIGHT_DEFAULT_WIDTH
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
        super::panels::sync_panels(self, cx);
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
                super::panels::sync_panels(this, cx);
                if list_held && !this.panes.left {
                    this.focus_after_list_hidden(window, cx);
                }
                cx.defer_in(window, |this, window, cx| {
                    super::panels::restore_widths(this, this.panes, window, cx);
                });
            });
            return;
        }
        if changed {
            let panes = self.panes;
            cx.defer_in(window, move |this, window, cx| {
                super::panels::restore_widths(this, panes, window, cx);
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
        if !self.panes.left || self.full_screen() {
            return false;
        }
        let want = self.layout.left_width;
        let Some(have) = self.columns.read(cx).sizes().first().copied() else {
            return false;
        };
        have + px(crate::design::geometry::shell::RESIZE_EPSILON) < want && self.side_fits(want)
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
            f32::from(self.right_fit()) + PAGE_INSET
        } else {
            0.
        };
        f32::from(self.viewport) - CENTER_PANEL_MIN - right
            + crate::design::geometry::shell::RESIZE_EPSILON
            >= f32::from(width)
    }

    pub(super) fn chosen_width(&self, width: Pixels) -> bool {
        width + px(crate::design::geometry::shell::RESIZE_EPSILON) >= self.layout.left_width
            || self.side_fits(self.layout.left_width)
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
