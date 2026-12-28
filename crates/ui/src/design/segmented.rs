use std::rc::Rc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, ClickEvent, Div, ElementId, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _,
    Window, div, px,
};
use kg_kit::base::TestSupportExt as _;
use kg_kit::component::tooltip::Tooltip;
use kg_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex};

use super::{SpaceStep, TypeScale as _, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

// The room inside the frame that the chosen segment's own border paints in.
const FRAME_INSET: f32 = 2.;
// The frame's own hairline, one point on each of its two edges.
const FRAME_EDGE: f32 = 1.;
// The narrowest a full-width segment may become before the set is unreadable.
pub(crate) const SEGMENT_MIN: f32 = 96.;

type Click = dyn Fn(&ClickEvent, &mut Window, &mut App);

/// One segment: its name, its chosen state, and what a press does.
pub(crate) struct Segment {
    id: SharedString,
    label: SharedString,
    detail: Option<SharedString>,
    icon: Option<kg_kit::icons::IconName>,
    selected: bool,
    disabled: bool,
    click: Rc<Click>,
}

impl Segment {
    pub(crate) fn new(
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        selected: bool,
        click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            detail: None,
            icon: None,
            selected,
            disabled: false,
            click: Rc::new(click),
        }
    }

    /// A muted tail on the segment, such as the branch after `Project folder`.
    pub(crate) fn detail(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub(crate) fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub(crate) fn icon(mut self, icon: kg_kit::icons::IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    fn name(&self) -> SharedString {
        match &self.detail {
            Some(detail) => format!("{} · {detail}", self.label).into(),
            None => self.label.clone(),
        }
    }
}

/// The one segmented choice.
pub(crate) struct Segmented {
    id: SharedString,
    name: SharedString,
    height: Option<f32>,
    full_width: bool,
    segments: Vec<Segment>,
}

impl Segmented {
    pub(crate) fn new(id: impl Into<SharedString>, name: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            height: None,
            full_width: false,
            segments: Vec::new(),
        }
    }

    /// The form's width: every segment takes an equal share of the column.
    pub(crate) fn full_width(mut self) -> Self {
        self.full_width = true;
        self
    }

    /// The row's own height: 32 in a form, the control height in a settings row.
    pub(crate) fn height(mut self, height: f32) -> Self {
        self.height = Some(height);
        self
    }

    pub(crate) fn segment(mut self, segment: Segment) -> Self {
        self.segments.push(segment);
        self
    }

    pub(crate) fn render(self, window: &mut Window, cx: &mut App) -> AnyElement {
        let height = self
            .height
            .unwrap_or_else(|| crate::theme::control_height(cx));
        let pad = space(SpaceStep::Sm, cx);
        let widest = (!self.full_width).then(|| widest(&self.segments, pad, window, cx));
        let mut frame = h_flex()
            .id(ElementId::Name(self.id.clone()))
            .h(px(height))
            .p(px(FRAME_INSET))
            .gap(px(FRAME_INSET))
            .border_1()
            .border_color(cx.theme().border)
            .rounded(cx.theme().radius)
            .bg(cx.theme().tab_bar_segmented)
            .ui_observe_as(Facts {
                role: gpui::Role::RadioGroup,
                ..Facts::button(self.name.clone())
            });
        if self.full_width {
            frame = frame.w_full();
        } else if let Some(width) = widest {
            // Content width means the row's right end, never the column's.
            let count = f32::from(u16::try_from(self.segments.len()).unwrap_or(u16::MAX));
            let gaps = (count - 1.).max(0.) * FRAME_INSET;
            frame = frame.w(px(count * width
                + gaps
                + 2. * FRAME_INSET
                + 2. * FRAME_EDGE));
        }
        let full_width = self.full_width;
        for item in &self.segments {
            let cell = Self::cell(full_width, item, widest, window, cx);
            frame = frame.child(cell);
        }
        frame.into_any_element()
    }

    fn cell(
        full_width: bool,
        item: &Segment,
        widest: Option<f32>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let focus = crate::design::tab_stop(window, cx, format!("{}-focus", item.id));
        let name = item.name();
        let click = item.click.clone();
        let mut toggle = segment(
            ElementId::Name(format!("{}-button", item.id).into()),
            item.selected,
            item.disabled,
            cx,
        )
        .w_full()
        .h_full()
        .px(px(space(SpaceStep::Sm, cx)))
        .track_focus(&focus)
        .when(!item.disabled, |toggle| {
            toggle.on_click(move |event, window, cx| click(event, window, cx))
        })
        .child(match item.icon {
            Some(icon) => h_flex()
                .items_center()
                .justify_center()
                .child(Icon::new(icon).with_size(px(16.)))
                .into_any_element(),
            None => h_flex()
                .items_center()
                .justify_center()
                .min_w_0()
                .gap(px(space(SpaceStep::Xs, cx)))
                .child(
                    div()
                        .id(ElementId::Name(format!("{}-label", item.id).into()))
                        .ui_container()
                        .flex_shrink_0()
                        .type_body(cx)
                        .child(item.label.clone()),
                )
                .children(item.detail.clone().map(|detail| {
                    div()
                        .id(ElementId::Name(format!("{}-detail", item.id).into()))
                        .ui_container()
                        .min_w_0()
                        .text_ellipsis()
                        .type_caption(cx)
                        .text_color(cx.theme().muted_foreground)
                        .child(format!("· {detail}"))
                }))
                .into_any_element(),
        });
        if item.detail.is_some() {
            let tip = name.clone();
            toggle = toggle.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx));
        }
        let cell = div()
            .id(ElementId::Name(item.id.clone()))
            .h_full()
            .occlude()
            .ui_report_as(Facts {
                role: gpui::Role::RadioButton,
                disabled: item.disabled,
                selected: Some(item.selected),
                focus: Some(focus),
                ..Facts::button(name)
            })
            .child(toggle);
        if full_width {
            cell.flex_1().min_w(px(SEGMENT_MIN))
        } else if let Some(width) = widest {
            cell.w(px(width))
        } else {
            cell
        }
        .into_any_element()
    }
}

// The width every segment takes at content width: the widest label or detail, plus its padding.
fn widest(segments: &[Segment], pad: f32, window: &mut Window, cx: &App) -> f32 {
    segments
        .iter()
        .map(|segment| {
            let mut width = if segment.icon.is_some() {
                16.
            } else {
                crate::design::text_width(
                    &segment.label,
                    &cx.theme().font_family,
                    crate::theme::type_body(cx),
                    FontWeight::SEMIBOLD,
                    window,
                )
            };
            if let Some(detail) = &segment.detail {
                width += space(SpaceStep::Xs, cx)
                    + crate::design::text_width(
                        detail,
                        &cx.theme().font_family,
                        crate::theme::type_caption(cx),
                        FontWeight::NORMAL,
                        window,
                    );
            }
            width + 2. * pad
        })
        .fold(0., f32::max)
}

fn segment(
    id: impl Into<ElementId>,
    selected: bool,
    disabled: bool,
    cx: &App,
) -> kg_kit::base::ObservedElement<Stateful<Div>> {
    let theme = cx.theme();
    let (fill, edge) = if selected {
        super::choice::colors(cx)
    } else {
        (theme.transparent, theme.transparent)
    };
    let ink = if disabled {
        crate::design::disabled_ink(cx)
    } else if selected {
        theme.foreground
    } else {
        theme.muted_foreground
    };
    let rounding = (theme.radius - px(FRAME_INSET)).max(px(2.));
    let hover = if selected { fill } else { theme.list_hover };
    let ring = theme.ring;
    div()
        .id(id.into())
        .test_support()
        .flex()
        .items_center()
        .justify_center()
        .min_w_0()
        .rounded(rounding)
        .border_1()
        .border_color(if selected { edge } else { theme.transparent })
        .bg(fill)
        .text_color(ink)
        .font_weight(if selected && !disabled {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::NORMAL
        })
        .focus_visible(move |line| line.border_color(ring))
        .when(!disabled, |button| button.hover(move |line| line.bg(hover)))
}
