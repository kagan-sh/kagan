use crate::kagan::right::state::Fill;
use gpui::{
    AnyElement, App, BoxShadow, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled, Window, div, px,
};

use kg_kit::component::ActiveTheme as _;

use crate::kagan::actions::ToggleRightSidebar;
use crate::kagan::screen::state::Shown;
use crate::kagan::screen::state::{Activation, Side};
use crate::kagan::{Kagan, right};
use crate::ui_observe::UiObserveExt as _;

use crate::design::fixed::PAGE_INSET;
use crate::design::{SpaceStep, space};

// Where a page's waiting drawer is drawn: in the drawer's own column beside the page, which already
// lost that width, or over the page's right edge, which must then keep clear of it.
enum Placement {
    Beside,
    Over,
}

impl Kagan {
    pub(in crate::kagan) fn toggle_sidebar(
        &mut self,
        _: &crate::kagan::actions::ToggleSidebar,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.in_settings() {
            return;
        }
        let open = !self.panes.left;
        if open {
            self.show_left(window, cx);
        } else {
            self.force_sidebar(true, false, window, cx);
        }
    }

    pub(in crate::kagan) fn show_left(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.force_sidebar(true, true, window, cx);
    }

    pub(in crate::kagan) fn toggle_right(
        &mut self,
        _: &ToggleRightSidebar,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.in_settings() || (!self.right_drawn() && !self.has_right_content(cx)) {
            return;
        }
        if self.panes.right {
            if self.right_holds_focus(window, cx) {
                self.focus_work(window, cx);
            }
            self.dismiss_overlay(Side::Right, window, cx);
            self.force_sidebar(false, false, window, cx);
            return;
        }
        if self.screen.drawn(Side::Right) {
            // An overlay the window drew (a waiting question) becomes the page's drawer when it
            // fits; when it does not, the toggle closes it.
            if self.drawer_fits() {
                self.force_sidebar(false, true, window, cx);
            } else {
                self.right.open = false;
                self.dismiss_overlay(Side::Right, window, cx);
            }
            return;
        }
        if self.pane_count(cx) > 0 {
            crate::kagan::right::tab::select_right_tab(
                self,
                crate::kagan::right::Tab::Questions,
                cx,
            );
        }
        self.load_changes(cx);
        self.load_details(cx);
        if self.screen.review().is_none() && self.drawer_fits() {
            self.force_sidebar(false, true, window, cx);
            return;
        }
        self.right.open = true;
        self.open_overlay(Side::Right, Activation::Focus, window, cx);
    }

    // The drawer drawn over the page, its scrim and all: the page is too narrow to hold it beside.
    pub(in crate::kagan) fn drawer_over_page(&self) -> bool {
        self.screen.drawn(Side::Right) && !self.panes.right && !self.in_settings()
    }

    pub(in crate::kagan) fn drawer_covers_center(&self, cx: &App) -> bool {
        matches!(self.drawer_placement(cx), Some(Placement::Over))
    }

    // Where a page's waiting drawer is drawn, when it is drawn over the page at all.
    fn drawer_placement(&self, cx: &App) -> Option<Placement> {
        self.drawer_over_page().then(|| {
            // A page has no work to give way, so the question's drawer takes the same column the
            // shell draws beside it; only a window too narrow to hold both covers the page.
            if !self.shows_a_thread(cx) && self.drawer_fits() {
                Placement::Beside
            } else {
                Placement::Over
            }
        })
    }

    // The drawer drawn over the page takes its right edge; a page whose actions sit there keeps
    // clear of it, and one whose drawer took its own column already lost that width.
    pub(in crate::kagan) fn drawer_inset(&self, cx: &App) -> f32 {
        match self.drawer_placement(cx) {
            Some(Placement::Over) => {
                crate::design::geometry::shell::RIGHT_DEFAULT_WIDTH + 2. * PAGE_INSET
            }
            None | Some(Placement::Beside) => 0.,
        }
    }

    pub(in crate::kagan) fn right_layer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.full_screen() {
            return None;
        }
        let layer = match self.drawer_placement(cx) {
            None => return None,
            Some(Placement::Beside) => div()
                .id("right-beside-column")
                .ui_container()
                .flex_none()
                .w(px(
                    crate::design::geometry::shell::RIGHT_DEFAULT_WIDTH + PAGE_INSET
                ))
                .child(self.drawer_column(super::RIGHT_OVERLAY, window, cx))
                .into_any_element(),
            Some(Placement::Over) => {
                let left = if self.panes.left {
                    f32::from(self.layout.left_width)
                } else {
                    0.
                } + PAGE_INSET;
                let dismiss = cx
                    .listener(|this, _, window, cx| this.dismiss_overlay(Side::Right, window, cx));
                let layer = div()
                    .id("right-overlay")
                    .ui_container()
                    .absolute()
                    .top(px(PAGE_INSET + crate::design::fixed::HEADER_HEIGHT))
                    .bottom(px(PAGE_INSET))
                    .right(px(PAGE_INSET))
                    .left(px(left));
                // The start form keeps composing under a waiting question, so its controls stay live:
                // there is no scrim over it, and Escape or the toggle still closes the drawer.
                let scrim = cx
                    .theme()
                    .background
                    .opacity(crate::design::alpha::DRAWER_SCRIM);
                let layer = match self.screen.shown() {
                    Shown::Start(_) => layer,
                    _ => layer.child(
                        div()
                            .id("right-overlay-scrim")
                            .ui_container()
                            .absolute()
                            .inset_0()
                            .occlude()
                            .bg(scrim)
                            .on_click(dismiss),
                    ),
                };
                let shadow = BoxShadow::new(
                    px(-space(SpaceStep::Sm, cx)),
                    px(0.),
                    crate::design::drawer_shadow(cx),
                )
                .blur_radius(px(space(SpaceStep::Xl, cx)));
                layer
                    .child(
                        div()
                            .id("right-overlay-panel")
                            .ui_container()
                            .key_context(super::RIGHT_OVERLAY)
                            .absolute()
                            .top_0()
                            .right_0()
                            .bottom_0()
                            .w(px(crate::design::geometry::shell::RIGHT_DEFAULT_WIDTH))
                            .occlude()
                            .shadow(vec![shadow])
                            .child(right::render(self, window, cx)),
                    )
                    .into_any_element()
            }
        };
        if matches!(self.screen.painted(Side::Right), Some(Activation::Focus)) {
            match self.overlay_focus(cx) {
                crate::kagan::needs::OverlayFocus::Answer(key) => {
                    let answer =
                        crate::design::tab_stop(window, cx, gpui::ElementId::Name(key.into()));
                    window.focus(&answer, cx);
                }
                crate::kagan::needs::OverlayFocus::Panel => {
                    crate::kagan::right::tab::focus_right_panel(self, window, cx);
                }
            }
        }
        Some(layer)
    }

    pub(in crate::kagan) fn center_drawn(&self) -> bool {
        self.right.fill != Fill::Window
    }

    pub(in crate::kagan) fn full_screen(&self) -> bool {
        self.right.fill == Fill::Window && self.right_drawn()
    }

    pub(in crate::kagan) fn right_drawn(&self) -> bool {
        self.panes.right || (self.screen.drawn(Side::Right) && !self.in_settings())
    }

    pub(in crate::kagan) fn right_mounted(&self) -> bool {
        self.right.open || self.screen.drawn(Side::Right)
    }
}
