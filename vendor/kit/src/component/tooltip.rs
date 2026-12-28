use std::{cell::RefCell, rc::Rc, time::Duration};

pub use crate::base::TooltipDefaults;
use crate::base::{Tooltip as BaseTooltip, TooltipTransition as BaseTooltipTransition};
use gpui::{
    AnyElement, AnyView, App, AppContext, AvailableSpace, Bounds, Context, ElementId, IntoElement,
    ParentElement, Pixels, Render, SharedString, Size, StyleRefinement, Styled, Window, div,
    prelude::FluentBuilder, px, size,
};

use crate::component::{
    ActiveTheme, ElementExt as _, StyledExt,
    animation::{EffectTransition, ease_in_out_cubic, ease_out_cubic},
};

pub(crate) fn init(_cx: &mut App) {}

enum TooltipContext {
    Text(SharedString),
    Element(Box<dyn Fn(&mut Window, &mut App) -> AnyElement>),
}

pub struct Tooltip {
    style: StyleRefinement,
    content: TooltipContext,
}

impl Tooltip {
    pub fn new(text: impl Into<SharedString>) -> Self {
        Self {
            style: StyleRefinement::default(),
            content: TooltipContext::Text(text.into()),
        }
    }

    pub fn element<E, F>(builder: F) -> Self
    where
        E: IntoElement,
        F: Fn(&mut Window, &mut App) -> E + 'static,
    {
        Self {
            style: StyleRefinement::default(),
            content: TooltipContext::Element(Box::new(move |window, cx| {
                builder(window, cx).into_any_element()
            })),
        }
    }

    pub fn build(self, _: &mut Window, cx: &mut App) -> AnyView {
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
                            .map(|this| match self.content {
                                TooltipContext::Text(ref text) => this.child(text.clone()),
                                TooltipContext::Element(ref builder) => {
                                    this.child(builder(window, cx))
                                }
                            }),
                    )
                }),
        )
    }
}

const ENTER_DURATION: Duration = Duration::from_millis(150);
const SLIDE_DURATION: Duration = Duration::from_millis(200);

#[derive(Default)]
struct TooltipMotion {
    drawn_size: Option<Size<Pixels>>,
    switch_from: Option<(usize, Size<Pixels>)>,
}

impl TooltipMotion {
    fn switch_from(&mut self, epoch: usize) -> Option<Size<Pixels>> {
        match self.switch_from {
            Some((switch_epoch, size)) if switch_epoch == epoch => Some(size),
            _ => {
                self.switch_from = self.drawn_size.map(|size| (epoch, size));
                self.drawn_size
            }
        }
    }
}

pub(crate) fn tooltip_renderer()
-> impl Fn(AnyView, BaseTooltipTransition, &mut Window, &mut App) -> AnyElement + 'static {
    let motion = Rc::new(RefCell::new(TooltipMotion::default()));
    move |content_view, transition, window, cx| {
        render_tooltip(content_view, transition, &motion, window, cx)
    }
}

fn render_tooltip(
    content_view: AnyView,
    transition: BaseTooltipTransition,
    motion: &Rc<RefCell<TooltipMotion>>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let record_size = {
        let motion = motion.clone();
        move |bounds: Bounds<Pixels>, _: &mut Window, _: &mut App| {
            motion.borrow_mut().drawn_size = Some(bounds.size);
        }
    };
    if cx.reduce_motion() {
        let view = div().child(content_view);
        return view.on_prepaint(record_size).into_any_element();
    }

    match transition {
        BaseTooltipTransition::Switch {
            epoch,
            previous,
            current,
        } => {
            let same_row = (current.origin.y - previous.origin.y).abs() < px(10.);
            if !same_row || !TooltipDefaults::global(cx).move_transition() {
                return div()
                    .child(content_view)
                    .on_prepaint(record_size)
                    .into_any_element();
            }
            let resize = motion
                .borrow_mut()
                .switch_from(epoch)
                .map(|from| (from, natural_size(&content_view, window, cx)))
                .filter(|(from, to)| from != to);
            let dx = current.center().x - previous.center().x;
            EffectTransition::new(SLIDE_DURATION)
                .ease(ease_in_out_cubic)
                .slide_x(-dx, px(0.))
                .when_some(resize, |transition, (from, to)| {
                    transition
                        .width(from.width, to.width)
                        .height(from.height, to.height)
                })
                .apply(
                    div()
                        .child(content_view)
                        .when_some(resize, |this, (from, to)| {
                            this.overflow_hidden()
                                .when(from.height == to.height, |this| this.whitespace_nowrap())
                        })
                        .on_prepaint(record_size),
                    ElementId::NamedInteger("tooltip-slide".into(), epoch as u64),
                )
                .into_any_element()
        }
        BaseTooltipTransition::Enter { epoch } => EffectTransition::new(ENTER_DURATION)
            .ease(ease_out_cubic)
            .slide_y(px(4.), px(0.))
            .fade(0.0, 1.0)
            .apply(
                div().child(content_view).on_prepaint(record_size),
                ElementId::NamedInteger("tooltip-enter".into(), epoch as u64),
            )
            .into_any_element(),
    }
}

fn natural_size(content_view: &AnyView, window: &mut Window, cx: &mut App) -> Size<Pixels> {
    div()
        .child(content_view.clone())
        .into_any_element()
        .layout_as_root(
            size(AvailableSpace::MaxContent, AvailableSpace::MaxContent),
            window,
            cx,
        )
}
