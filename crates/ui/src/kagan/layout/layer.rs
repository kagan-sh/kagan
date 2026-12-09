use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled, Window, div, px,
};

use crate::kagan::screen::{Activation, Side};
use crate::kagan::{Kagan, ToggleRightSidebar, right};
use crate::ui_observe::UiObserveExt as _;

use crate::design::fixed::PAGE_INSET;

impl Kagan {
    pub(in crate::kagan) fn toggle_sidebar(
        &mut self,
        _: &crate::kagan::ToggleSidebar,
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
            self.select_right_tab(crate::kagan::right::Tab::Questions, cx);
        }
        self.load_changes(cx);
        if self.screen.review().is_none() && self.drawer_fits() {
            self.force_sidebar(false, true, window, cx);
            return;
        }
        self.right.open = true;
        self.open_overlay(Side::Right, Activation::Focus, window, cx);
    }

    pub(in crate::kagan) fn right_layer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.screen.drawn(Side::Right) || self.panes.right || self.in_settings() {
            return None;
        }
        // A page has no work to give way, so the question's drawer takes a column and the page keeps
        // its width and its controls; only a window too narrow to hold both still covers the page.
        let layer = if !self.shows_a_thread(cx) && self.drawer_fits() {
            self.question_column(window, cx)
        } else {
            let left = if self.panes.left {
                f32::from(self.layout.left_width)
            } else {
                0.
            } + PAGE_INSET;
            let dismiss =
                cx.listener(|this, _, window, cx| this.dismiss_overlay(Side::Right, window, cx));
            div()
                .id("right-overlay")
                .ui_container()
                .absolute()
                .top(px(PAGE_INSET + crate::design::fixed::HEADER_HEIGHT))
                .bottom(px(PAGE_INSET))
                .right(px(PAGE_INSET))
                .left(px(left))
                .child(
                    div()
                        .id("right-overlay-scrim")
                        .ui_container()
                        .absolute()
                        .inset_0()
                        .occlude()
                        .on_click(dismiss),
                )
                .child(
                    div()
                        .id("right-overlay-panel")
                        .ui_container()
                        .key_context(super::RIGHT_OVERLAY)
                        .absolute()
                        .top_0()
                        .right_0()
                        .bottom_0()
                        .w(px(right::WIDTH))
                        .bg(cx.theme().sidebar)
                        .border_l_1()
                        .border_color(cx.theme().border)
                        .rounded(px(crate::theme::radius(cx)))
                        .occlude()
                        .child(right::render(self, window, cx)),
                )
                .into_any_element()
        };
        if matches!(self.screen.painted(Side::Right), Some(Activation::Focus)) {
            match self.overlay_focus(cx) {
                crate::kagan::needs::OverlayFocus::Answer(key) => {
                    let answer =
                        crate::kagan::tab_stop(window, cx, gpui_kit::ElementId::Name(key.into()));
                    window.focus(&answer, cx);
                }
                crate::kagan::needs::OverlayFocus::Panel => self.focus_right_panel(window, cx),
            }
        }
        Some(layer)
    }

    // The drawer's own column (`shell::drawer`), drawn for a question that arrived before the person
    // opened one. It keeps the overlay's key context, so Escape takes back the question it opened.
    fn question_column(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id("page-drawer")
            .ui_container()
            .key_context(super::RIGHT_OVERLAY)
            .flex_none()
            .w(px(right::WIDTH + PAGE_INSET))
            .h_full()
            .min_h_0()
            .pt(px(PAGE_INSET))
            .pb(px(PAGE_INSET))
            .child(
                div()
                    .id("page-drawer-column")
                    .ui_container()
                    .w(px(right::WIDTH))
                    .h_full()
                    .min_h_0()
                    .child(right::render(self, window, cx)),
            )
            .into_any_element()
    }

    pub(in crate::kagan) fn center_drawn(&self) -> bool {
        self.right.fill != right::Fill::Window
    }

    pub(in crate::kagan) fn right_drawn(&self) -> bool {
        self.panes.right || (self.screen.drawn(Side::Right) && !self.in_settings())
    }

    pub(in crate::kagan) fn right_mounted(&self) -> bool {
        self.right.open || self.screen.drawn(Side::Right)
    }
}
