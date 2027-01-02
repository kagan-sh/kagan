use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled, div, px,
};
use kg_kit::component::input::Input;
use kg_kit::component::{ActiveTheme as _, IconName, Sizable as _, h_flex, v_flex};
use kg_ui_shared::brand::ringed_mark;
use kg_ui_shared::design::{Button, radius};
use kg_ui_shared::theme::{Tone, TypeScale as _, added};
use kg_ui_shared::ui_observe::UiObserveExt as _;
use kg_ui_shared::ui_registry::Facts;

use crate::pairing::{PairingStatus, ReadyPair, short_device_id, short_host_id, verification_code};

use super::host::PhoneHost;
use super::widgets::{CTA, PhoneExt as _, TAP, clear_button, field_error, icon, meta_pair};

pub(super) fn render_pair<H: PhoneHost>(host: &H, cx: &mut Context<H>) -> AnyElement {
    let submit_label = match host.pairing_status() {
        PairingStatus::Redeeming => "Pairing…",
        PairingStatus::Paired(_) => "Connecting…",
        _ => "Pair & Connect",
    };
    let busy = matches!(
        host.pairing_status(),
        PairingStatus::Redeeming | PairingStatus::Paired(_)
    );
    let content = match host.pairing_status() {
        PairingStatus::AwaitingApproval {
            device_id,
            device_name,
            host_name,
            unreachable,
            ..
        } => render_awaiting_approval(
            host,
            device_id,
            device_name,
            host_name,
            unreachable.as_deref(),
            cx,
        ),
        status => render_pair_form(host, status, submit_label, busy, cx),
    };
    let body = v_flex()
        .p(px(20.0))
        .gap(px(20.0))
        .child(
            h_flex()
                .gap(px(14.0))
                .items_center()
                .child(ringed_mark(cx.theme().action, 44.0))
                .child(
                    v_flex()
                        .grow()
                        .gap(px(2.0))
                        .child(div().title_ink(cx).child("Pair with your host"))
                        .child(
                            div()
                                .cap_dim(cx)
                                .line()
                                .child("Encrypted directly to your host. No account or relay."),
                        ),
                ),
        )
        .child(content);
    v_flex()
        .id("phone-pair")
        .flex_1()
        .min_h_0()
        .child(
            v_flex()
                .id("phone-pair-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .restrict_scroll_to_axis()
                .track_scroll(host.page_scroll())
                .child(body),
        )
        .into_any_element()
}

fn render_pair_form<H: PhoneHost>(
    host: &H,
    status: &PairingStatus,
    submit_label: &'static str,
    busy: bool,
    cx: &mut Context<H>,
) -> AnyElement {
    let scan_button = Button::secondary("phone-pair-scan", "Scan QR code")
        .icon(IconName::Maximize)
        .fill()
        .h(px(TAP))
        .accessible_name("Scan pairing QR code")
        .on_click(cx.listener(|this, _, window, cx| {
            this.start_qr_scan(window, cx);
        }));
    let paste_button = Button::secondary("phone-pair-uri-paste", "Paste link")
        .icon(IconName::Copy)
        .fill()
        .h(px(TAP))
        .accessible_name("Paste pairing link")
        .on_click(cx.listener(|this, _, window, cx| {
            this.paste_pairing_link(window, cx);
        }));
    let active_host = host.host_label();
    let has_uri = !host.uri_input().read(cx).value().is_empty();
    let mut uri_field = Input::new(host.uri_input())
        .large()
        .body_ink(cx)
        .aria_label("Pairing link");
    if has_uri {
        uri_field = uri_field.suffix(
            clear_button("phone-pair-uri-clear", "Clear pairing link", cx).on_click(cx.listener(
                |this, _, window, cx| {
                    this.clear_uri_input(window, cx);
                },
            )),
        );
    }
    v_flex()
        .gap(px(16.0))
        .child(onboarding_steps(cx))
        .child(
            v_flex()
                .id("phone-pair-uri")
                .gap(px(8.0))
                .child(div().cap_dim(cx).strong().child("Pairing link"))
                .child(uri_field)
                .child(
                    h_flex()
                        .w_full()
                        .gap(px(8.0))
                        .child(div().grow().child(scan_button))
                        .child(div().grow().child(paste_button)),
                )
                .when_some(host.pair_ready(), |col, ready| {
                    col.child(ready_pair_callout(ready, &active_host, cx))
                })
                .when_some(host.pair_hint(), |col, hint| {
                    col.child(
                        div()
                            .id("phone-pair-hint")
                            .cap_dim(cx)
                            .line()
                            .child(hint.to_owned()),
                    )
                })
                .when_some(host.uri_error(), |col, error| {
                    col.child(field_error("phone-pair-uri-error", error, cx))
                }),
        )
        .child(
            v_flex()
                .id("phone-pair-alias")
                .gap(px(8.0))
                .child(div().cap_dim(cx).strong().child("Host alias (optional)"))
                .child(
                    Input::new(host.alias_input())
                        .large()
                        .body_ink(cx)
                        .aria_label("Host alias"),
                ),
        )
        .child(
            v_flex()
                .id("phone-pair-label")
                .gap(px(8.0))
                .child(div().cap_dim(cx).strong().child("Device name"))
                .child(
                    Input::new(host.label_input())
                        .large()
                        .body_ink(cx)
                        .aria_label("Device name"),
                )
                .when_some(host.label_error(), |col, error| {
                    col.child(field_error("phone-pair-label-error", error, cx))
                }),
        )
        .children(pair_status_row(status, cx))
        .child(
            Button::primary("phone-pair-submit", submit_label)
                .fill()
                .h(px(CTA))
                .when(busy, |button| button.loading().disabled(submit_label))
                .on_click(cx.listener(|this, _, _, cx| this.start_pairing(cx))),
        )
        .into_any_element()
}

fn render_awaiting_approval<H: PhoneHost>(
    host: &H,
    device_id: &str,
    device_name: &str,
    host_name: &str,
    unreachable: Option<&str>,
    cx: &mut Context<H>,
) -> AnyElement {
    let checking = host.approval_checking();
    let primary_label = if checking {
        "Checking…"
    } else if unreachable.is_some() {
        "Retry"
    } else {
        "Check now"
    };
    let header_mark = if unreachable.is_some() {
        icon(IconName::TriangleAlert, 18.0, cx.theme().warning).into_any_element()
    } else {
        Tone::Busy.mark(cx)
    };
    v_flex()
        .id("phone-pair-awaiting")
        .gap(px(16.0))
        .p(px(16.0))
        .panel(cx)
        .child(
            h_flex()
                .gap(px(10.0))
                .items_center()
                .child(header_mark)
                .child(
                    div()
                        .grow()
                        .body_ink(cx)
                        .strong()
                        .line()
                        .child("Waiting for approval on your host"),
                ),
        )
        .child(
            div()
                .type_caption(cx)
                .line()
                .dim(cx)
                .child("Confirm this code matches in Kagan Desktop → Settings → Remote (or your host CLI) and click Approve."),
        )
        .child(verification_code_box(
            verification_code(device_id),
            short_device_id(device_id),
            cx,
        ))
        .child(
            v_flex()
                .gap(px(8.0))
                .child(meta_pair("Device", device_name, cx))
                .child(meta_pair("Host", host_name, cx)),
        )
        .when_some(unreachable, |col, message| {
            col.child(unreachable_callout(message, cx))
        })
        .child(
            v_flex()
                .gap(px(8.0))
                .child(
                    Button::primary("phone-pair-check", primary_label)
                        .fill()
                        .h(px(CTA))
                        .when(checking, |button| {
                            button.loading().disabled("Checking approval")
                        })
                        .on_click(cx.listener(|this, _, _, cx| this.check_approval_now(cx))),
                )
                .child(
                    Button::secondary("phone-pair-cancel", "Cancel")
                        .fill()
                        .h(px(TAP))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.cancel_awaiting_approval(cx);
                        })),
                ),
        )
        .into_any_element()
}

fn onboarding_steps(cx: &App) -> AnyElement {
    let steps = [
        "1. Open Kagan Desktop → Settings → Remote, or run kg host pair on Linux.",
        "2. Scan the QR code or copy the pairing link.",
        "3. Tap Pair & Connect to pair this device.",
    ];
    v_flex()
        .id("phone-pair-steps")
        .gap(px(6.0))
        .p(px(14.0))
        .panel(cx)
        .children(
            steps
                .into_iter()
                .map(|step| div().cap_dim(cx).line().child(step)),
        )
        .into_any_element()
}

fn ready_pair_callout(ready: &ReadyPair, active_host: &str, cx: &App) -> AnyElement {
    let ok = added(cx);
    v_flex()
        .id("phone-pair-ready")
        .gap(px(6.0))
        .p(px(12.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(ok.opacity(0.4))
        .bg(ok.opacity(0.12))
        .child(
            h_flex()
                .gap(px(8.0))
                .items_center()
                .child(icon(IconName::CircleCheck, 16.0, ok))
                .child(div().type_caption(cx).strong().ink(cx).child("Ready to pair")),
        )
        .child(
            div()
                .font_family(cx.theme().mono_font_family.clone())
                .cap_dim(cx)
                .ellipsis()
                .child(format!(
                    "{} · {}",
                    short_host_id(&ready.host_id),
                    ready.endpoint
                )),
        )
        .when(ready.replacing_active, |col| {
            col.child(div().cap_dim(cx).line().child(format!(
                "Connected to {active_host}. Pairing switches hosts only when you tap Pair & Connect."
            )))
        })
        .into_any_element()
}

fn verification_code_box(code: String, short_id: String, cx: &App) -> AnyElement {
    v_flex()
        .id("phone-pair-code")
        .items_center()
        .gap(px(6.0))
        .py(px(16.0))
        .px(px(12.0))
        .rounded(px(radius(cx)))
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().background)
        .child(div().cap_dim(cx).strong().child("Verification code"))
        .child(
            div()
                .font_family(cx.theme().mono_font_family.clone())
                .text_size(px(24.0))
                .strong()
                .ink(cx)
                .child(code),
        )
        .child(
            div()
                .font_family(cx.theme().mono_font_family.clone())
                .cap_dim(cx)
                .child(short_id),
        )
        .into_any_element()
}

fn unreachable_callout(message: &str, cx: &App) -> AnyElement {
    let warn = cx.theme().warning;
    h_flex()
        .id("phone-pair-unreachable")
        .gap(px(8.0))
        .p(px(12.0))
        .items_start()
        .rounded(px(8.0))
        .border_1()
        .border_color(warn.opacity(0.4))
        .bg(warn.opacity(0.12))
        .child(icon(IconName::TriangleAlert, 16.0, warn))
        .child(
            div()
                .grow()
                .type_caption(cx)
                .line()
                .ink(cx)
                .child(message.to_owned()),
        )
        .into_any_element()
}

fn pair_status_row(status: &PairingStatus, cx: &App) -> Option<AnyElement> {
    let (text, failed) = match status {
        PairingStatus::Idle => return None,
        PairingStatus::Redeeming => ("Pairing with host…".to_owned(), false),
        PairingStatus::Paired(outcome) => (
            format!("Connecting to {}…", short_host_id(&outcome.host_id)),
            false,
        ),
        PairingStatus::AwaitingApproval { device_id, .. } => (
            format!("Waiting for approval for {}", short_device_id(device_id)),
            false,
        ),
        PairingStatus::Failed(message) => (message.clone(), true),
    };
    let color = if failed {
        cx.theme().danger
    } else {
        cx.theme().muted_foreground
    };
    Some(
        h_flex()
            .id("phone-pair-status")
            .gap(px(8.0))
            .items_center()
            .ui_observe_as(Facts::label("Pairing status", text.clone()))
            .when(failed, |row| {
                row.child(icon(IconName::CircleAlert, 16.0, color))
            })
            .child(
                div()
                    .grow()
                    .type_caption(cx)
                    .line()
                    .text_color(color)
                    .child(text),
            )
            .into_any_element(),
    )
}
