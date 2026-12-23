use crate::design::Diamond;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    Styled as _, div, px, relative,
};
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::{h_flex, v_flex};

use super::section;
use super::specimens::{MERIDIAN_LEDGER, MERIDIAN_TICKS};
use crate::design::{self, SpaceStep, TypeScale as _, fixed, radius, space};
use crate::kagan::design::state::Page;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

impl Page {
    pub(super) fn meridian_section(cx: &mut Context<Self>) -> AnyElement {
        let strip = meridian_strip(cx);
        let ledger = meridian_ledger(cx);
        section(
            "design-meridian-section",
            "Meridian and ledger",
            h_flex()
                .items_start()
                .gap(px(space(SpaceStep::Xl, cx)))
                .child(ledger)
                .child(strip),
            cx,
        )
    }
}

fn meridian_strip(cx: &App) -> AnyElement {
    let ticks = MERIDIAN_TICKS.into_iter().enumerate().map(|(index, at)| {
        div()
            .id(format!("design-meridian-tick-{}", index + 1))
            .ui_observe_as(Facts::button(format!("Message {}", index + 1)))
            .absolute()
            .top(relative(at))
            .right(px(space(SpaceStep::Sm, cx)))
            .child(Diamond::Ran.mark(fixed::MERIDIAN_TICK, cx))
    });
    div()
        .id("design-meridian")
        .ui_observe_as(Facts::label("Meridian", "3 messages"))
        .relative()
        .w(px(design::gallery::MERIDIAN))
        .h(px(design::gallery::MERIDIAN))
        .child(
            div()
                .absolute()
                .top(px(space(SpaceStep::Sm, cx)))
                .bottom(px(space(SpaceStep::Sm, cx)))
                .right(px(space(SpaceStep::Sm, cx)))
                .w(px(fixed::HAIRLINE))
                .bg(cx.theme().border),
        )
        .children(ticks)
        .child(
            div()
                .id("design-meridian-bar")
                .ui_observe_as(Facts::label("Message in view", "in view"))
                .absolute()
                .top(relative(0.56))
                .right(px(
                    space(SpaceStep::Sm, cx) - (fixed::MERIDIAN_BAR - fixed::HAIRLINE) / 2.
                ))
                .w(px(fixed::MERIDIAN_BAR))
                .h(px(fixed::GAP_TIGHT))
                .rounded(px(fixed::GAP_TIGHT / 2.))
                .bg(cx.theme().foreground),
        )
        .into_any_element()
}

fn meridian_ledger(cx: &App) -> AnyElement {
    let ink = cx.theme().foreground;
    let muted = cx.theme().muted_foreground;
    let mono = cx.theme().mono_font_family.clone();
    let rows = MERIDIAN_LEDGER
        .into_iter()
        .map(|(time, yours, text, view)| {
            let (id, label, detail, diamond) = if yours {
                (
                    "design-diamond-yours",
                    "Filled diamond",
                    "yours",
                    Diamond::Ran,
                )
            } else {
                (
                    "design-diamond-agent",
                    "Hollow diamond",
                    "the agent's",
                    Diamond::Next,
                )
            };
            let mark = div()
                .id(id)
                .ui_observe_as(Facts::label(label, detail))
                .child(diamond.mark(fixed::MERIDIAN_TICK, cx));
            h_flex()
                .h(px(design::ROW_ONE_LINE))
                .gap(px(space(SpaceStep::Sm, cx)))
                .px(px(space(SpaceStep::Sm, cx)))
                .rounded(px(radius(cx)))
                .when(view, |row| row.bg(cx.theme().sidebar_accent))
                .child(
                    div()
                        .flex_shrink_0()
                        .w(px(crate::theme::mono_width(5, cx)))
                        .font_family(mono.clone())
                        .type_caption(cx)
                        .text_color(muted)
                        .child(time),
                )
                .child(mark)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_ellipsis()
                        .type_body(cx)
                        .text_color(if yours { ink } else { muted })
                        .child(text),
                )
        });
    design::popover::card(
        "design-meridian-ledger",
        design::popover::Width::At(design::gallery::LEDGER),
        cx,
    )
    .ui_observe_as(Facts::label("Message ledger", "open"))
    .child(v_flex().children(rows))
    .into_any_element()
}
