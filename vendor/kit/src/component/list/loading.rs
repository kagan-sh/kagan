use super::ListItem;
use crate::component::{ActiveTheme as _, StyledExt as _, v_flex};
use gpui::{
    Animation, AnimationExt as _, IntoElement, ParentElement as _, RenderOnce, StyleRefinement,
    Styled, Window, bounce, div, ease_in_out,
};
use std::time::Duration;

#[derive(IntoElement)]
pub struct Loading;

#[derive(IntoElement)]
struct LoadingBar {
    secondary: bool,
    style: StyleRefinement,
}

impl LoadingBar {
    fn new(secondary: bool) -> Self {
        Self {
            secondary,
            style: StyleRefinement::default(),
        }
    }
}

impl Styled for LoadingBar {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for LoadingBar {
    fn render(self, _window: &mut Window, cx: &mut gpui::App) -> impl IntoElement {
        let base_opacity = self.style.opacity.unwrap_or(1.);
        div()
            .w_full()
            .h_4()
            .rounded(cx.theme().radius)
            .bg(if self.secondary {
                cx.theme().skeleton.opacity(0.5).into()
            } else {
                cx.theme().skeleton
            })
            .refine_style(&self.style)
            .with_animation(
                "skeleton",
                Animation::new(Duration::from_secs(2))
                    .repeat()
                    .with_easing(bounce(ease_in_out)),
                move |this, delta| {
                    let pulse = 1.0 - delta * 0.5;
                    this.opacity(base_opacity * pulse)
                },
            )
    }
}

#[derive(IntoElement)]
struct LoadingItem;

impl RenderOnce for LoadingItem {
    fn render(self, _window: &mut gpui::Window, _cx: &mut gpui::App) -> impl IntoElement {
        ListItem::new("skeleton").disabled(true).child(
            v_flex()
                .gap_1p5()
                .overflow_hidden()
                .child(LoadingBar::new(false).h_5().w_48().max_w_full())
                .child(LoadingBar::new(true).h_3().w_64().max_w_full()),
        )
    }
}

impl RenderOnce for Loading {
    fn render(self, _window: &mut gpui::Window, _cx: &mut gpui::App) -> impl IntoElement {
        v_flex()
            .py_2p5()
            .gap_3()
            .child(LoadingItem)
            .child(LoadingItem)
            .child(LoadingItem)
    }
}
