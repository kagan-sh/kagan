//! What the usage popover draws: one header, one section per sign-in, and one row per limit.

use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, ElementId, Entity, FocusHandle, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, Styled as _, Window, div, px,
};
use kg_domain::{UsageAccount, UsageOp, UsageProvider, UsageStatus, UsageWindow};

use super::Usage;
use super::limit::{elapsed, limit_row};
use crate::design::IconButton;
use crate::kagan::controls::control;
use crate::kagan::picker::mark::command_mark;
use crate::theme::{SpaceStep, Tone, TypeScale as _, fixed, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

use fixed::USAGE_WIDTH as WIDTH;
use fixed::{USAGE_HEAD as HEAD_ROW, USAGE_ROW as LIMIT_ROW, USAGE_ROWS as LIMIT_ROWS};

pub(super) fn panel(usage: &Entity<Usage>, window: &mut Window, cx: &mut App) -> AnyElement {
    let state = usage.read(cx);
    let view = state.view.clone();
    let loading = state.loading;
    let failure = state.failure.clone();
    let fetched = view
        .as_ref()
        .and_then(|view| view.accounts.iter().filter_map(|a| a.fetched_at).max());
    let failed = failure.is_some()
        || view.as_ref().is_some_and(|view| {
            view.accounts
                .iter()
                .any(|a| matches!(a.status, UsageStatus::Stale | UsageStatus::Error { .. }))
        });
    let refresh = crate::kagan::tab_stop(window, cx, "usage-refresh-focus");
    // A render cannot move the keyboard; the frame after the card opens can, and the handle is
    // this card's own, so the control the person lands on is the one that reports the focus.
    if usage.update(cx, |usage, _| usage.settle()) {
        let first = refresh.clone();
        window.defer(cx, move |window, cx| window.focus(&first, cx));
    }
    let head = header(usage, fetched, failed, loading, &refresh, cx);
    let Some(view) = view else {
        let text = failure.unwrap_or_else(|| "Loading usage…".to_owned());
        return alone(vec![refresh], head, line("usage-loading", text, cx));
    };
    let doors: Vec<(UsageProvider, FocusHandle)> = view
        .accounts
        .iter()
        .filter(|account| account.status == UsageStatus::Expired)
        .map(|account| {
            (
                account.provider,
                crate::kagan::tab_stop(
                    window,
                    cx,
                    format!("usage-sign-in-{}-focus", account.provider.label()),
                ),
            )
        })
        .collect();
    let mut stops = vec![refresh];
    stops.extend(doors.iter().map(|(_, focus)| focus.clone()));
    if !view.enabled {
        let text = "Provider usage is off. Turn it on with `kg preference set usage-limits true`.";
        return alone(stops, head, line("usage-off", text.to_owned(), cx));
    }
    if view.accounts.is_empty() {
        let text =
            "No signed-in providers found. Sign in with `claude` or `codex login` in a terminal.";
        return alone(stops, head, line("usage-empty", text.to_owned(), cx));
    }
    let now = kg_domain::unix_now();
    // A sign-in with nothing to list still says its one line.
    let rows: f32 = view
        .accounts
        .iter()
        .map(|account| match account.status {
            UsageStatus::Ok | UsageStatus::Stale => account.windows.len(),
            _ => 1,
        })
        .map(|rows| f32::from(u16::try_from(rows).unwrap_or(u16::MAX)))
        .sum();
    // The window holds one head and eight limit rows; a later head and the ninth row scroll.
    let heads = f32::from(u16::try_from(view.accounts.len()).unwrap_or(u16::MAX));
    let natural = heads * HEAD_ROW + rows * LIMIT_ROW;
    let height = natural.min(HEAD_ROW + LIMIT_ROWS * LIMIT_ROW);
    let lines: Vec<AnyElement> = view
        .accounts
        .iter()
        .map(|account| {
            let door = doors
                .iter()
                .find(|(provider, _)| *provider == account.provider)
                .map(|(_, focus)| focus.clone());
            section(usage, account, now, door.as_ref(), cx).into_any_element()
        })
        .collect();
    let scroll = usage.read(cx).scroll.clone();
    let port = crate::design::scroll_port(
        "usage-scroll",
        "usage-rows",
        "usage-scrollbar",
        lines,
        &scroll,
        cx,
    );
    let sections = div()
        .id("usage-list")
        .ui_container()
        .w_full()
        .h(px(height))
        .min_h(px(height))
        .max_h(px(height))
        .child(port);
    let mut body = v_flex().child(head).child(sections);
    if let Some(failure) = failure {
        body = body.child(issue_line(
            "usage-failure",
            failure,
            Tone::Needs.color(cx),
            cx,
        ));
    }
    panel_body(stops, body)
}

// The card when it has no sections to draw: its header and one sentence.
fn alone(stops: Vec<FocusHandle>, head: AnyElement, sentence: AnyElement) -> AnyElement {
    panel_body(stops, v_flex().child(head).child(sentence))
}

// The popover's frame and its keyboard ring: Tab and Shift-Tab walk its own controls and stop
// there, so the window behind the card is never reached.
fn panel_body(stops: Vec<FocusHandle>, body: impl IntoElement) -> AnyElement {
    let forward = stops.clone();
    let backward = stops;
    div()
        .id("usage-body")
        .w(px(WIDTH))
        .key_context(super::CONTEXT)
        .on_action(move |_: &super::Next, window, cx| {
            step(&forward, false, window, cx);
        })
        .on_action(move |_: &super::Previous, window, cx| {
            step(&backward, true, window, cx);
        })
        .child(body)
        .into_any_element()
}

// The keyboard's next stop inside the card, wrapping at either end.
fn step(stops: &[FocusHandle], back: bool, window: &mut Window, cx: &mut App) {
    let Some(last) = stops.len().checked_sub(1) else {
        return;
    };
    let at = window
        .focused(cx)
        .and_then(|focused| stops.iter().position(|stop| *stop == focused));
    let next = match (at, back) {
        (Some(at), false) => (at + 1) % stops.len(),
        (Some(at), true) => (at + last) % stops.len(),
        (None, false) => 0,
        (None, true) => last,
    };
    if let Some(stop) = stops.get(next) {
        window.focus(stop, cx);
    }
}

// The popover's one header: what it is, when it was read, and the refresh, which becomes the retry
// when the last refresh failed.
fn header(
    usage: &Entity<Usage>,
    fetched: Option<i64>,
    failed: bool,
    loading: bool,
    refresh: &FocusHandle,
    cx: &mut App,
) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let owner = usage.clone();
    let now = kg_domain::unix_now();
    let when = fetched.map(|at| {
        let age = elapsed((now - at).max(0));
        if failed {
            format!("showing {}", age.old())
        } else {
            format!("updated {}", age.ago())
        }
    });
    let tone = if failed { Tone::Needs.color(cx) } else { muted };
    let (id, label) = if failed {
        ("usage-retry", "Retry")
    } else {
        ("usage-refresh", "Refresh")
    };
    let mut row = h_flex()
        .id("usage-head")
        .ui_container()
        .h(px(HEAD_ROW))
        .px(px(space(SpaceStep::Sm, cx)))
        .gap(px(space(SpaceStep::Sm, cx)))
        .items_center()
        .child(div().type_body(cx).font_semibold().child("Usage"));
    if let Some(when) = when {
        row = row.child(
            div()
                .id("usage-when")
                .ui_observe_as(Facts::label(when.clone(), when.clone()))
                .type_caption(cx)
                .font_family(cx.theme().mono_font_family.clone())
                .text_color(tone)
                .child(when),
        );
    }
    if loading {
        row = row.child(mono("reading…".to_owned(), muted, cx));
    }
    row.child(div().flex_1())
        .child(control(
            id,
            Facts {
                focus: Some(refresh.clone()),
                ..Facts::button(label)
            },
            IconButton::new(
                format!("{id}-button"),
                gpui_kit::assets::IconName::RotateCw,
                label,
            )
            .tooltip(label)
            .focus(refresh)
            .on_click(move |_, _, cx| {
                owner.update(cx, |usage, cx| usage.load(UsageOp::Refresh, cx));
            }),
        ))
        .into_any_element()
}

// One sign-in: its seal, its name, its plan and its account, then one row per limit.
fn section(
    usage: &Entity<Usage>,
    account: &UsageAccount,
    now: i64,
    door: Option<&FocusHandle>,
    cx: &mut App,
) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let provider = account.provider;
    let slug = provider.label().to_lowercase();
    let mut head = h_flex()
        .id(ElementId::Name(
            format!("usage-account-{}", provider.label()).into(),
        ))
        .ui_container()
        .h(px(HEAD_ROW))
        .flex_shrink_0()
        .px(px(space(SpaceStep::Sm, cx)))
        .gap(px(space(SpaceStep::Sm, cx)))
        .items_center()
        .child(seal(provider, cx))
        .child(div().type_body(cx).child(provider.label()));
    if let Some(plan) = &account.plan {
        head = head.child(
            div()
                .h(px(fixed::SEGMENT_ITEM))
                .px(px(space(SpaceStep::Sm, cx)))
                .flex()
                .items_center()
                .rounded_full()
                .border_1()
                .border_color(cx.theme().border)
                .child(mono(title_case(plan), muted, cx)),
        );
    }
    if let Some(email) = &account.email {
        head = head.child(div().flex_1()).child(
            div()
                .min_w_0()
                .max_w(px(fixed::USAGE_ACCOUNT))
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .child(mono(email.clone(), muted, cx)),
        );
    }
    let mut body = v_flex().child(head);
    body = match &account.status {
        UsageStatus::Ok | UsageStatus::Stale => windows(provider, &account.windows, now, body, cx),
        UsageStatus::Expired => {
            let owner = usage.clone();
            body.child(
                h_flex()
                    .id(ElementId::Name(format!("usage-signed-out-{slug}").into()))
                    .ui_container()
                    .h(px(LIMIT_ROW))
                    .flex_shrink_0()
                    .px(px(space(SpaceStep::Sm, cx)))
                    .gap(px(space(SpaceStep::Sm, cx)))
                    .items_center()
                    .child(
                        div()
                            .type_body(cx)
                            .text_color(Tone::Needs.color(cx))
                            .child("Signed out."),
                    )
                    .child(div().flex_1())
                    .child(control(
                        ElementId::Name(format!("usage-sign-in-{slug}").into()),
                        Facts {
                            focus: door.cloned(),
                            ..Facts::button(format!("Sign in to {}", provider.label()))
                        },
                        {
                            let mut button = gpui_kit::component::button::Button::new(
                                ElementId::Name(format!("usage-sign-in-{slug}-button").into()),
                            )
                            .small()
                            .ghost()
                            .label("Sign in…")
                            .on_click(move |_, _, cx| {
                                owner.update(cx, |usage, cx| usage.sign_in(provider, cx));
                            });
                            if let Some(door) = door {
                                button = button.track_focus(door);
                            }
                            button
                        },
                    )),
            )
        }
        UsageStatus::NoLimits => body.child(issue_line(
            format!("usage-no-limits-{slug}"),
            "No subscription limits.".to_owned(),
            cx.theme().muted_foreground,
            cx,
        )),
        UsageStatus::Error { message } => body.child(issue_line(
            format!("usage-error-{slug}"),
            message.clone(),
            Tone::Needs.color(cx),
            cx,
        )),
    };
    body.into_any_element()
}

fn windows(
    provider: UsageProvider,
    windows: &[UsageWindow],
    now: i64,
    body: gpui_kit::Div,
    cx: &mut App,
) -> gpui_kit::Div {
    windows
        .iter()
        .enumerate()
        .fold(body, |body, (index, window)| {
            body.child(limit_row(provider, index, window, now, cx))
        })
}

// The agent's seal: the one mark every screen uses for what runs a thread (C35, C36). A sign-in has
// no thread state, so it wears the idle seal's mark.
fn seal(provider: UsageProvider, cx: &mut App) -> AnyElement {
    let command = match provider {
        UsageProvider::Claude => "claude",
        UsageProvider::Codex => "codex",
        UsageProvider::Agy => "agy",
    };
    let glyph = command_mark(command).map_or(crate::design::Glyph::Terminal, |path| {
        crate::design::Glyph::Agent(path)
    });
    crate::design::Seal::new(
        format!("usage-{}", provider.label()),
        Tone::Idle,
        glyph,
        provider.label(),
    )
    .build(cx)
}

fn line(id: &str, text: String, cx: &App) -> AnyElement {
    let tone = cx.theme().muted_foreground;
    issue_line(ElementId::Name(id.to_owned().into()), text, tone, cx)
}

// One sentence under a sign-in: what is off, or what failed, at the row's own inset.
fn issue_line(id: impl Into<ElementId>, text: String, tone: Hsla, cx: &App) -> AnyElement {
    let label = text.clone();
    div()
        .id(id)
        .ui_observe_as(Facts::label(label.clone(), label))
        .px(px(space(SpaceStep::Sm, cx)))
        .pb(px(space(SpaceStep::Xs, cx)))
        .type_caption(cx)
        .text_color(tone)
        .child(text)
        .into_any_element()
}

/// An 11-point mono label, the tone its meaning carries.
pub(super) fn mono(text: String, tone: Hsla, cx: &App) -> AnyElement {
    div()
        .type_caption(cx)
        .font_family(cx.theme().mono_font_family.clone())
        .text_color(tone)
        .child(text)
        .into_any_element()
}

fn title_case(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}
