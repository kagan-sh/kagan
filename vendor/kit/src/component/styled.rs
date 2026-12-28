pub use crate::base::{FocusableExt, RoleOverride, StyledExt, box_shadow, h_flex, v_flex};
pub use crate::component::sizing::{Sizable, Size, StyleSized};
use gpui::{
    App, Bounds, BoxShadow, Corners, Edges, Hsla, InteractiveElement as _, ParentElement, Pixels,
    StyleRefinement, Styled, Window, canvas, div, hsla, prelude::FluentBuilder as _, px,
};
use std::{cell::RefCell, rc::Rc};

use crate::component::ActiveTheme as _;

pub(crate) const FOCUS_RING_WIDTH: Pixels = px(2.);
pub(crate) const FOCUS_RING_OPACITY: f32 = 1.;

const SURFACE_SHADOW_INK: f32 = 0.1;

const POPOVER_RING_INK: f32 = 0.1;

pub(crate) fn popover_ring(cx: &App) -> Hsla {
    cx.theme().foreground.alpha(POPOVER_RING_INK)
}

pub(crate) fn popover_shadow(ring: Hsla, strength: f32) -> Vec<BoxShadow> {
    let strength = strength.clamp(0., 1.);
    let ink = hsla(0., 0., 0., SURFACE_SHADOW_INK * strength);
    vec![
        BoxShadow::new(px(0.), px(0.), ring.alpha(ring.a * strength))
            .blur_radius(px(0.))
            .spread_radius(px(1.)),
        BoxShadow::new(px(0.), px(4.), ink)
            .blur_radius(px(3.))
            .spread_radius(px(-1.)),
        BoxShadow::new(px(0.), px(2.), ink)
            .blur_radius(px(2.))
            .spread_radius(px(-2.)),
    ]
}

pub trait ThemeStyled: Styled + Sized {
    fn focus_ring_style(self, window: &Window, cx: &App) -> Self
    where
        Self: ParentElement;

    fn popover_style(self, cx: &App) -> Self;

    fn rounded_full_style(self, cx: &App) -> Self {
        self.rounded(cx.theme().radius_full())
    }
}

impl<T: Styled + Sized> ThemeStyled for T {
    fn focus_ring_style(self, window: &Window, cx: &App) -> Self
    where
        Self: ParentElement,
    {
        focus_style(self, FocusLine::Edge, window, cx)
    }

    fn popover_style(self, cx: &App) -> Self {
        let theme = cx.theme();
        self.bg(theme.popover)
            .text_color(theme.popover_foreground)
            .shadow(popover_shadow(popover_ring(cx), 1.))
            .rounded(theme.radius)
    }
}

fn border_widths(style: &StyleRefinement, rem_size: Pixels) -> Edges<Pixels> {
    let width = |value: Option<gpui::AbsoluteLength>| {
        value.map(|v| v.to_pixels(rem_size)).unwrap_or_default()
    };
    let widths = &style.border_widths;
    Edges {
        top: width(widths.top),
        bottom: width(widths.bottom),
        left: width(widths.left),
        right: width(widths.right),
    }
}

fn corner_radii(style: &StyleRefinement, rem_size: Pixels) -> Corners<Pixels> {
    let radius = |value: Option<gpui::AbsoluteLength>| {
        value.map(|v| v.to_pixels(rem_size)).unwrap_or_default()
    };
    let radii = &style.corner_radii;
    Corners {
        top_left: radius(radii.top_left),
        top_right: radius(radii.top_right),
        bottom_left: radius(radii.bottom_left),
        bottom_right: radius(radii.bottom_right),
    }
}

fn corner_radii_refinement(radius: Corners<Pixels>) -> StyleRefinement {
    let mut style = StyleRefinement::default();
    style.corner_radii.top_left = Some(radius.top_left.into());
    style.corner_radii.top_right = Some(radius.top_right.into());
    style.corner_radii.bottom_left = Some(radius.bottom_left.into());
    style.corner_radii.bottom_right = Some(radius.bottom_right.into());
    style
}

#[derive(Clone, Copy)]
pub(crate) enum FocusLine {
    Edge,
}

pub(crate) fn focus_style<T: Styled + ParentElement>(
    element: T,
    line: FocusLine,
    window: &Window,
    cx: &App,
) -> T {
    focus_style_in(element, line, None, window, cx)
}

pub(crate) fn focus_style_in<T: Styled + ParentElement>(
    mut element: T,
    line: FocusLine,
    layer: Option<&FocusRingLayer>,
    window: &Window,
    cx: &App,
) -> T {
    let theme = cx.theme();
    if theme.focus_ring {
        return focus_ring_in(
            element.border_color(theme.ring),
            window,
            theme.ring.alpha(FOCUS_RING_OPACITY),
            layer,
        );
    }

    let rem_size = window.rem_size();
    if border_widths(element.style(), rem_size).any(|width| *width > Pixels::ZERO) {
        return element.border_color(theme.ring);
    }

    let (color, inset) = match line {
        FocusLine::Edge => (theme.ring, Pixels::ZERO),
    };
    let radius =
        corner_radii(element.style(), rem_size).map(|value| (*value - inset).max(Pixels::ZERO));
    element.child(
        div()
            .when(cfg!(test), |this| {
                this.debug_selector(|| "focus-ring".into())
            })
            .flex_none()
            .absolute()
            .top(inset)
            .left(inset)
            .right(inset)
            .bottom(inset)
            .border_1()
            .border_color(color)
            .refine_style(&corner_radii_refinement(radius)),
    )
}

pub(crate) fn focus_ring_in<T: Styled + ParentElement>(
    mut element: T,
    window: &Window,
    color: Hsla,
    layer: Option<&FocusRingLayer>,
) -> T {
    let rem_size = window.rem_size();
    let border_widths = border_widths(element.style(), rem_size);
    let radius = corner_radii(element.style(), rem_size).map(|value| *value + FOCUS_RING_WIDTH);
    let inset = FOCUS_RING_WIDTH;
    let top = -(inset + border_widths.top);
    let left = -(inset + border_widths.left);
    let right = -(inset + border_widths.right);
    let bottom = -(inset + border_widths.bottom);

    if let Some(layer) = layer {
        layer.0.borrow_mut().ring = Some((radius, color));
        let slot = layer.0.clone();
        return element.child(
            canvas(
                move |bounds, _, _| slot.borrow_mut().bounds = Some(bounds),
                |_, _, _, _| {},
            )
            .absolute()
            .top(top)
            .left(left)
            .right(right)
            .bottom(bottom),
        );
    }

    element.child(
        focus_ring_band(radius, color)
            .top(top)
            .left(left)
            .right(right)
            .bottom(bottom),
    )
}

fn focus_ring_band(radius: Corners<Pixels>, color: Hsla) -> gpui::Div {
    div()
        .when(cfg!(test), |this| {
            this.debug_selector(|| "focus-ring".into())
        })
        .flex_none()
        .absolute()
        .border(FOCUS_RING_WIDTH)
        .border_color(color)
        .refine_style(&corner_radii_refinement(radius))
}

#[derive(Default)]
struct FocusRingSlot {
    ring: Option<(Corners<Pixels>, Hsla)>,
    bounds: Option<Bounds<Pixels>>,
}

#[derive(Clone, Default)]
pub(crate) struct FocusRingLayer(Rc<RefCell<FocusRingSlot>>);
