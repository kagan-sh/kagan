use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled, div, px,
};
use kg_domain::{InteractionOption, OptionRole, PendingInteraction};
use kg_kit::component::{ActiveTheme as _, IconName, h_flex, v_flex};
use kg_ui_shared::approval::{CardStyle, Fill, answers, card_chrome};
use kg_ui_shared::design::{Button, radius};
use kg_ui_shared::theme::{TypeScale as _, added};
use kg_ui_shared::ui_observe::UiObserveExt as _;
use kg_ui_shared::ui_registry::Facts;

use super::host::PhoneHost;
use super::widgets::{PhoneExt as _, TAP, empty_state, field_error, icon, now_ms, recency};

pub(super) fn render_approvals<H: PhoneHost>(
    host: &H,
    pending: &[PendingInteraction],
    root: bool,
    cx: &mut Context<H>,
) -> AnyElement {
    if pending.is_empty() {
        return empty_state(
            "phone-approvals-empty",
            IconName::CircleCheck,
            "No pending approvals",
            if root {
                "Approvals from your threads show up here."
            } else {
                "Nothing is waiting on you in this thread."
            },
            cx,
        );
    }
    let now = now_ms();
    let cards = pending.iter().map(|asked| {
        let standalone = root
            && host
                .model()
                .snapshot
                .standalone_approvals
                .iter()
                .any(|item| item.id == asked.id);
        approval_card(host, asked, root, standalone, now, cx)
    });
    v_flex()
        .id(if root {
            "phone-approvals"
        } else {
            "phone-thread-approvals"
        })
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .restrict_scroll_to_axis()
        .child(
            v_flex()
                .w_full()
                .p(px(16.0))
                .pb(px(24.0))
                .gap(px(12.0))
                .children(cards),
        )
        .into_any_element()
}

fn approval_header<H: PhoneHost>(
    host: &H,
    asked: &PendingInteraction,
    root: bool,
    standalone: bool,
    age: String,
    cx: &mut Context<H>,
) -> Option<AnyElement> {
    if !root {
        return (!age.is_empty()).then(|| div().cap_dim(cx).child(age).into_any_element());
    }
    let thread_label = if standalone {
        "Kagan Host".to_owned()
    } else {
        host.model()
            .thread(&asked.thread_id)
            .map_or_else(|| "Thread".to_owned(), |thread| thread.title.clone())
    };
    let target_thread = (!standalone).then(|| asked.thread_id.clone());
    let mut header = h_flex()
        .id(ElementId::Name(
            format!("phone-approval-thread-{}", asked.id.0).into(),
        ))
        .min_h(px(36.0))
        .gap(px(6.0))
        .items_center()
        .child(icon(
            if standalone {
                IconName::Cpu
            } else {
                IconName::MessagesSquare
            },
            14.0,
            cx.theme().muted_foreground,
        ))
        .child(
            div()
                .grow()
                .cap_dim(cx)
                .strong()
                .ellipsis()
                .child(thread_label),
        );
    if !age.is_empty() {
        header = header.child(div().cap_dim(cx).child(age));
    }
    if let Some(thread_id) = target_thread {
        header = header
            .cursor_pointer()
            .child(icon(
                IconName::ChevronRight,
                14.0,
                cx.theme().muted_foreground,
            ))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_thread(thread_id.clone(), window, cx);
            }));
    }
    Some(header.into_any_element())
}

fn answer_click<H: PhoneHost>(
    asked: &PendingInteraction,
    standalone: bool,
    option: &InteractionOption,
    cx: &mut Context<H>,
) -> impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut App) + 'static {
    let thread_id = (!standalone).then(|| asked.thread_id.clone());
    let interaction_id = asked.id.clone();
    let option_id = option.id.clone();
    let option_label = option.label.clone();
    cx.listener(move |this, _, _, cx| {
        this.answer_approval(
            thread_id.clone(),
            interaction_id.clone(),
            option_id.clone(),
            option_label.clone(),
            cx,
        );
    })
}

pub(super) fn approval_fill_button<H: PhoneHost>(
    id: String,
    asked: &PendingInteraction,
    standalone: bool,
    option: &InteractionOption,
    fill: Fill,
    height: f32,
    cx: &mut Context<H>,
) -> Button {
    let button = match fill {
        Fill::Action => Button::primary(id, option.label.clone()),
        Fill::Quiet => Button::secondary(id, option.label.clone()),
    };
    button
        .h(px(height))
        .on_click(answer_click(asked, standalone, option, cx))
}

fn approval_option_button<H: PhoneHost>(
    host: &H,
    asked: &PendingInteraction,
    standalone: bool,
    option: &InteractionOption,
    fill: Fill,
    answered: bool,
    cx: &mut Context<H>,
) -> AnyElement {
    let busy = host.answering().is_some_and(|(id, _)| id == &asked.id);
    let current = host
        .answering()
        .is_some_and(|(id, picked)| id == &asked.id && picked == &option.id);
    let disabled = busy || answered;
    let id = format!("phone-answer-{}-{}", asked.id.0, option.id);
    if option.role == Some(OptionRole::Destructive) {
        let danger = cx.theme().danger;
        let label = option.label.clone();
        return h_flex()
            .id(ElementId::Name(id.into()))
            .w_full()
            .h(px(TAP))
            .px(px(14.0))
            .gap(px(8.0))
            .items_center()
            .justify_center()
            .rounded(px(radius(cx)))
            .border_1()
            .border_color(danger.opacity(if disabled { 0.2 } else { 0.45 }))
            .bg(danger.opacity(if disabled { 0.06 } else { 0.14 }))
            .when(!disabled, gpui::Styled::cursor_pointer)
            .ui_observe_as(Facts::button(label.clone()))
            .when(!disabled, |el| {
                el.on_click(answer_click(asked, standalone, option, cx))
            })
            .child(icon(IconName::TriangleAlert, 16.0, danger))
            .child(
                div()
                    .type_body(cx)
                    .strong()
                    .text_color(danger)
                    .child(if current {
                        "Sending…".to_owned()
                    } else {
                        label
                    }),
            )
            .into_any_element();
    }
    approval_fill_button(id, asked, standalone, option, fill, TAP, cx)
        .fill()
        .when(current, Button::loading)
        .when(disabled, |button| {
            button.disabled(if answered {
                "Answered"
            } else {
                "Sending answer…"
            })
        })
        .into_any_element()
}

fn approval_card<H: PhoneHost>(
    host: &H,
    asked: &PendingInteraction,
    root: bool,
    standalone: bool,
    now: i64,
    cx: &mut Context<H>,
) -> AnyElement {
    let busy = host.answering().is_some_and(|(id, _)| id == &asked.id);
    let answered = host.answered_approvals().get(&asked.id).cloned();
    let inline_error = host.approval_errors().get(&asked.id).cloned();
    let header = approval_header(
        host,
        asked,
        root,
        standalone,
        recency(asked.created_at, now),
        cx,
    );
    let detail = asked
        .detail
        .as_ref()
        .map(|detail| approval_detail(detail, cx));
    let options: Vec<AnyElement> = answers(&asked.options, asked.is_permission())
        .into_iter()
        .map(|(option, fill)| {
            approval_option_button(
                host,
                asked,
                standalone,
                &option,
                fill,
                answered.is_some(),
                cx,
            )
        })
        .collect();
    card_chrome(
        ElementId::Name(format!("phone-approval-{}", asked.id.0).into()),
        CardStyle::Question,
        cx,
    )
    .when_some(header, gpui::ParentElement::child)
    .child(
        div()
            .body_ink(cx)
            .strong()
            .line()
            .child(asked.title.clone()),
    )
    .when_some(detail, gpui::ParentElement::child)
    .when_some(inline_error, |card, error| {
        card.child(field_error(
            format!("phone-approval-err-{}", asked.id.0),
            &error,
            cx,
        ))
    })
    .when(busy, |card| {
        card.child(div().cap_dim(cx).child("Sending answer…"))
    })
    .when_some(answered.as_ref(), |card, label| {
        card.child(approval_answered_badge(label, cx))
    })
    .when(answered.is_none(), |card| {
        card.child(v_flex().w_full().gap(px(8.0)).children(options))
    })
    .into_any_element()
}

fn approval_answered_badge(label: &str, cx: &App) -> AnyElement {
    let ok = added(cx);
    h_flex()
        .gap(px(8.0))
        .p(px(10.0))
        .items_center()
        .rounded(px(8.0))
        .bg(ok.opacity(0.12))
        .child(icon(IconName::CircleCheck, 16.0, ok))
        .child(
            div()
                .type_caption(cx)
                .strong()
                .text_color(ok)
                .child(format!("Answered · {label}")),
        )
        .into_any_element()
}

fn approval_detail(detail: &kg_domain::ApprovalDetail, cx: &App) -> AnyElement {
    let mut col = v_flex().gap(px(8.0));
    if let Some(source) = &detail.source {
        col = col.child(div().cap_dim(cx).child(source.clone()));
    }
    if let Some(command) = &detail.command {
        col = col.child(
            div()
                .p(px(10.0))
                .rounded(px(8.0))
                .bg(cx.theme().background)
                .font_family(cx.theme().mono_font_family.clone())
                .type_caption(cx)
                .ink(cx)
                .line()
                .child(command.clone()),
        );
    }
    if let Some(path) = &detail.path {
        col = col.child(div().cap_dim(cx).child(path.clone()));
    }
    if !detail.powers.is_empty() {
        let powers = detail
            .powers
            .iter()
            .map(|power| {
                h_flex()
                    .gap(px(6.0))
                    .items_start()
                    .child(div().cap_dim(cx).child("•"))
                    .child(
                        div()
                            .grow()
                            .type_caption(cx)
                            .line()
                            .ink(cx)
                            .child(power.clone()),
                    )
                    .into_any_element()
            })
            .collect::<Vec<_>>();
        col = col.child(
            v_flex()
                .gap(px(4.0))
                .child(div().cap_dim(cx).strong().child("Powers"))
                .children(powers),
        );
    }
    if let Some(caution) = &detail.caution {
        let warn = cx.theme().warning;
        col = col.child(
            h_flex()
                .gap(px(8.0))
                .p(px(10.0))
                .items_start()
                .rounded(px(8.0))
                .border_1()
                .border_color(warn.opacity(0.4))
                .bg(warn.opacity(0.12))
                .child(icon(IconName::TriangleAlert, 15.0, warn))
                .child(
                    div()
                        .grow()
                        .type_caption(cx)
                        .line()
                        .text_color(warn)
                        .child(caution.clone()),
                ),
        );
    }
    col.into_any_element()
}
