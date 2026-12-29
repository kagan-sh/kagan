use gpui::{
    App, AppContext as _, Context, IntoElement, ParentElement, Render, SharedString,
    StyleRefinement, Styled, Window, div, prelude::FluentBuilder, px,
};

use crate::base::Tooltip as BaseTooltip;
use crate::component::{ActiveTheme, StyledExt};

pub struct Tooltip {
    style: StyleRefinement,
    content: SharedString,
}

impl Tooltip {
    pub fn new(text: impl Into<SharedString>) -> Self {
        Self {
            style: StyleRefinement::default(),
            content: text.into(),
        }
    }

    pub fn build(self, _: &mut Window, cx: &mut App) -> gpui::AnyView {
        cx.new(|_| self).into()
    }
}

impl FluentBuilder for Tooltip {}
impl Styled for Tooltip {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}
impl Render for Tooltip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().child(
            BaseTooltip::new("tooltip-popup")
                .h_flex()
                .font_family(cx.theme().font_family.clone())
                .m_3()
                .bg(cx.theme().popover)
                .text_color(cx.theme().popover_foreground)
                .border_1()
                .border_color(cx.theme().border)
                .shadow_md()
                .rounded(cx.theme().radius)
                .justify_between()
                .py_0p5()
                .px_2()
                .text_size(px(13.))
                .gap_3()
                .refine_style(&self.style)
                .map(|this| {
                    this.child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .child(self.content.clone()),
                    )
                }),
        )
    }
}
