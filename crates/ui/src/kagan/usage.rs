//! The provider usage button in the sidebar footer and its popover (decision 268, C38). The window
//! only shows what the `Op` returns; the popover refreshes itself while it is open.

use std::time::Duration;

use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    Anchor, AnyElement, App, Bounds, Context, ElementId, Entity, Hsla, InteractiveElement as _,
    IntoElement, ParentElement as _, PathBuilder, StatefulInteractiveElement as _, Styled as _,
    Task, Window, canvas, div, fill, point, px, size, svg,
};
use kg_core::Workspace;
use kg_domain::{
    Op, OpError, OpResult, ProjectId, Run, ThreadOp, UsageAccount, UsageOp, UsageProvider,
    UsageStatus, UsageView, UsageWindow, resets_in,
};

use super::controls::control;
use crate::design::IconButton;
use crate::kagan::picker::mark::command_mark;
use crate::theme::{SpaceStep, Tone, TypeScale as _, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

const FRESH_FOR: Duration = Duration::from_secs(120);
const WIDTH: f32 = 340.;
// The popover's header row, its limit rows, and where the list starts to scroll: eight limits.
const HEAD_ROW: f32 = 32.;
const LIMIT_ROW: f32 = 28.;
const LIMIT_ROWS: f32 = 8.;
const METER: f32 = 10.;

#[derive(Default)]
pub(crate) struct Usage {
    enabled: bool,
    open: bool,
    view: Option<UsageView>,
    failure: Option<String>,
    loading: bool,
    fetch: Option<Task<()>>,
    timer: Option<Task<()>>,
}

impl Usage {
    pub(crate) fn set_enabled(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.enabled == on {
            return;
        }
        if on {
            self.enabled = true;
        } else {
            *self = Self::default();
        }
        cx.notify();
    }

    pub(crate) fn enabled(&self) -> bool {
        self.enabled
    }

    pub(crate) fn toggle(&mut self, cx: &mut Context<Self>) {
        if self.enabled {
            let open = !self.open;
            self.set_open(open, cx);
        }
    }

    fn set_open(&mut self, open: bool, cx: &mut Context<Self>) {
        self.open = open;
        self.timer = None;
        if open {
            self.load(UsageOp::Show, cx);
            self.timer = Some(cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(FRESH_FOR).await;
                    if this
                        .update(cx, |usage, cx| usage.load(UsageOp::Show, cx))
                        .is_err()
                    {
                        break;
                    }
                }
            }));
        }
        cx.notify();
    }

    fn load(&mut self, op: UsageOp, cx: &mut Context<Self>) {
        self.loading = true;
        let task = Workspace::dispatch(Op::Usage(op), cx);
        self.fetch = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            _ = this.update(cx, |usage, cx| usage.apply(result, cx));
        }));
        cx.notify();
    }

    fn apply(&mut self, result: Result<OpResult, OpError>, cx: &mut Context<Self>) {
        self.loading = false;
        match result {
            Ok(OpResult::Usage(view)) => {
                self.failure = None;
                self.view = Some(view);
            }
            Ok(_) => {}
            Err(error) => self.failure = Some(error.to_string()),
        }
        cx.notify();
    }

    // The door an expired sign-in offers: the provider's own sign-in, in a terminal thread of its
    // own, because that is where the provider asks for it.
    fn sign_in(&mut self, provider: UsageProvider, cx: &mut Context<Self>) {
        let program = match provider {
            UsageProvider::Claude => "claude",
            UsageProvider::Codex => "codex login",
        }
        .to_owned();
        let title = format!("Sign in to {}", provider.label());
        let task = Workspace::dispatch(
            Op::Thread(ThreadOp::Run(Run {
                link: kg_domain::Link::Terminal,
                project_id: ProjectId::personal(),
                program,
                title: Some(title),
                environment: kg_domain::EnvironmentSpec::Personal,
                visibility: None,
                parent_thread_id: None,
                quiet: false,
                lifecycle_owner_thread_id: None,
                options: Vec::new(),
                metadata: None,
            })),
            cx,
        );
        self.fetch = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            _ = this.update(cx, |usage, cx| match result {
                Ok(_) => usage.set_open(false, cx),
                Err(error) => {
                    usage.failure = Some(error.to_string());
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }
}

pub(super) fn control_for(usage: &Entity<Usage>, window: &mut Window, cx: &mut App) -> AnyElement {
    let open = usage.read(cx).open;
    let owner = usage.clone();
    let content = usage.clone();
    let focus = crate::kagan::tab_stop(window, cx, "usage-focus");
    let trigger = gpui_kit::component::button::Button::new("usage-control")
        .small()
        .ghost()
        .icon(gpui_kit::assets::IconName::ChartPie)
        .accessibility_label("Provider usage")
        .tooltip("Provider usage")
        .track_focus(&focus);
    control(
        "usage",
        Facts {
            focus: Some(focus),
            ..Facts::button("Provider usage")
        },
        gpui_kit::component::popover::Popover::new("usage-popover")
            .anchor(Anchor::BottomLeft)
            .trigger(trigger)
            .open(open)
            .on_open_change(move |open, _, cx| {
                owner.update(cx, |usage, cx| usage.set_open(*open, cx));
            })
            .content(move |_, _, cx| {
                control(
                    "usage-panel",
                    Facts {
                        role: gpui_kit::Role::Group,
                        ..Facts::button("Provider usage")
                    },
                    panel(&content, cx),
                )
            }),
    )
    .into_any_element()
}

fn panel(usage: &Entity<Usage>, cx: &mut App) -> AnyElement {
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
    let head = header(usage, fetched, failed, loading, cx);
    let Some(view) = view else {
        return v_flex()
            .w(px(WIDTH))
            .child(head)
            .child(
                line(
                    "usage-loading",
                    failure
                        .clone()
                        .unwrap_or_else(|| "Loading usage…".to_owned()),
                    cx,
                )
                .into_any_element(),
            )
            .into_any_element();
    };
    if !view.enabled {
        return v_flex()
            .w(px(WIDTH))
            .child(head)
            .child(line(
                "usage-off",
                "Provider usage is off. Turn it on with `kg preference set usage-limits true`."
                    .to_owned(),
                cx,
            ))
            .into_any_element();
    }
    if view.accounts.is_empty() {
        return v_flex()
            .w(px(WIDTH))
            .child(head)
            .child(line(
                "usage-empty",
                "No signed-in providers found. Sign in with `claude` or `codex login` in a terminal."
                    .to_owned(),
                cx,
            ))
            .into_any_element();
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
    // Eight limit rows and every sign-in's head stay in view; past that the list scrolls.
    let heads = f32::from(u16::try_from(view.accounts.len()).unwrap_or(u16::MAX)) * HEAD_ROW;
    let list = v_flex()
        .children(
            view.accounts
                .iter()
                .map(|account| section(usage, account, now, cx).into_any_element()),
        )
        .max_h(px(heads + rows.min(LIMIT_ROWS) * LIMIT_ROW))
        .overflow_y_scrollbar();
    let sections = div().id("usage-list").ui_container().child(list);
    let mut body = v_flex().w(px(WIDTH)).child(head).child(sections);
    if let Some(failure) = failure {
        body = body.child(issue_line(
            "usage-failure",
            failure,
            Tone::Needs.color(cx),
            cx,
        ));
    }
    body.into_any_element()
}

// The popover's one header: what it is, when it was read, and the refresh, which becomes the retry
// when the last refresh failed.
fn header(
    usage: &Entity<Usage>,
    fetched: Option<i64>,
    failed: bool,
    loading: bool,
    cx: &mut App,
) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let owner = usage.clone();
    let now = kg_domain::unix_now();
    let when = fetched.map(|at| match at {
        at if failed => format!("showing {} old", resets_in(at, now)),
        at => format!("updated {} ago", resets_in(at, now)),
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
        row = row.child(mono(when, tone, cx));
    }
    if loading {
        row = row.child(mono("reading…".to_owned(), muted, cx));
    }
    row.child(div().flex_1())
        .child(control(
            id,
            Facts::button(label),
            IconButton::new(
                format!("{id}-button"),
                gpui_kit::assets::IconName::RotateCw,
                label,
            )
            .tooltip(label)
            .on_click(move |_, _, cx| {
                owner.update(cx, |usage, cx| usage.load(UsageOp::Refresh, cx));
            }),
        ))
        .into_any_element()
}

// One sign-in: its seal, its name, its plan and its account, then one row per limit.
fn section(usage: &Entity<Usage>, account: &UsageAccount, now: i64, cx: &mut App) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let provider = account.provider;
    let mut head = h_flex()
        .id(ElementId::Name(
            format!("usage-account-{}", provider.label()).into(),
        ))
        .ui_container()
        .h(px(HEAD_ROW))
        .px(px(space(SpaceStep::Sm, cx)))
        .gap(px(space(SpaceStep::Sm, cx)))
        .items_center()
        .child(seal(provider, cx))
        .child(div().type_body(cx).child(provider.label()));
    if let Some(plan) = &account.plan {
        head = head.child(
            div()
                .h(px(18.))
                .px(px(space(SpaceStep::Xs, cx) + 3.))
                .flex()
                .items_center()
                .rounded(px(999.))
                .border_1()
                .border_color(cx.theme().border)
                .child(mono(title_case(plan), muted, cx)),
        );
    }
    if let Some(email) = &account.email {
        head = head.child(div().flex_1()).child(
            div()
                .min_w_0()
                .max_w(px(130.))
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .child(mono(email.clone(), muted, cx)),
        );
    }
    let mut body = v_flex().child(head);
    body = match &account.status {
        UsageStatus::Ok | UsageStatus::Stale => windows(&account.windows, now, body, cx),
        UsageStatus::Expired => {
            let owner = usage.clone();
            body.child(
                h_flex()
                    .id("usage-signed-out")
                    .ui_container()
                    .h(px(LIMIT_ROW))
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
                        "usage-sign-in",
                        Facts::button(format!("Sign in to {}", provider.label())),
                        gpui_kit::component::button::Button::new("usage-sign-in-button")
                            .small()
                            .ghost()
                            .label("Sign in…")
                            .on_click(move |_, _, cx| {
                                owner.update(cx, |usage, cx| usage.sign_in(provider, cx));
                            }),
                    )),
            )
        }
        UsageStatus::NoLimits => body.child(line(
            "usage-no-limits",
            "No subscription limits.".to_owned(),
            cx,
        )),
        UsageStatus::Error { message } => body.child(issue_line(
            "usage-error",
            message.clone(),
            Tone::Needs.color(cx),
            cx,
        )),
    };
    body.into_any_element()
}

fn windows(windows: &[UsageWindow], now: i64, body: gpui_kit::Div, cx: &mut App) -> gpui_kit::Div {
    windows
        .iter()
        .enumerate()
        .fold(body, |body, (index, window)| {
            body.child(limit_row(index, window, now, cx))
        })
}

fn limit_row(index: usize, window: &UsageWindow, now: i64, cx: &mut App) -> AnyElement {
    let hot = window.percent >= 80.;
    let tone = if hot {
        Tone::Needs.color(cx)
    } else {
        cx.theme().foreground
    };
    let muted = cx.theme().muted_foreground;
    let line_color = cx.theme().border;
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a percentage is exact in f32"
    )]
    let fraction = (window.percent / 100.0) as f32;
    let reset = window.resets_at.map_or_else(
        || "The provider gave no reset time".to_owned(),
        |at| format!("Resets {}", absolute_reset(at)),
    );
    let left = window.resets_at.map_or_else(
        || "no reset time".to_owned(),
        |at| format!("{} left", resets_in(at, now)),
    );
    let words = limit_words(&window.label);
    let said = format!("{words} {:.0}%, {left}", window.percent);
    h_flex()
        .id(ElementId::Name(format!("usage-limit-{index}").into()))
        .ui_container()
        .aria_label(said)
        .h(px(LIMIT_ROW))
        .px(px(space(SpaceStep::Sm, cx)))
        .gap(px(space(SpaceStep::Sm, cx)))
        .items_center()
        .tooltip(move |window, cx| Tooltip::new(reset.clone()).build(window, cx))
        .child(
            div()
                .w(px(92.))
                .flex_shrink_0()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .type_body(cx)
                .text_color(muted)
                .child(words),
        )
        .child(meter(fraction, tone, line_color))
        .child(div().w(px(40.)).flex_shrink_0().text_right().child(mono(
            format!("{:.0}%", window.percent),
            tone,
            cx,
        )))
        .child(
            div()
                .w(px(64.))
                .flex_shrink_0()
                .text_right()
                .child(mono(left, muted, cx)),
        )
        .into_any_element()
}

// The limit's meter: a dotted hairline for the whole window, a 2-point line for what is used, and
// the C37 diamond where that line ends. GPUI cannot turn a box, so the diamond is a painted path.
fn meter(fraction: f32, tone: Hsla, line: Hsla) -> AnyElement {
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            let top = bounds.origin.y;
            let middle = top + px(METER / 2.);
            let left = bounds.origin.x;
            let end = left + bounds.size.width;
            let mut at = left;
            while at < end {
                let width = px(2.).min(end - at);
                window.paint_quad(fill(
                    Bounds {
                        origin: point(at, middle),
                        size: size(width, px(1.)),
                    },
                    line,
                ));
                at += px(4.);
            }
            let used = bounds.size.width * fraction;
            if used <= px(0.) {
                return;
            }
            window.paint_quad(fill(
                Bounds {
                    origin: point(left, middle - px(1.)),
                    size: size(used, px(2.)),
                },
                tone,
            ));
            let tip = left + used;
            let mut diamond = PathBuilder::fill();
            diamond.move_to(point(tip, middle - px(3.)));
            diamond.line_to(point(tip + px(3.), middle));
            diamond.line_to(point(tip, middle + px(3.)));
            diamond.line_to(point(tip - px(3.), middle));
            diamond.close();
            if let Ok(path) = diamond.build() {
                window.paint_path(path, tone);
            }
        },
    )
    .flex_1()
    .h(px(METER))
    .into_any_element()
}

// The agent's seal: its one-tone mark inside a hairline circle (C35, C36).
fn seal(provider: UsageProvider, cx: &App) -> AnyElement {
    let color = cx.theme().muted_foreground;
    let command = match provider {
        UsageProvider::Claude => "claude",
        UsageProvider::Codex => "codex",
    };
    let mark = command_mark(command).unwrap_or_default();
    div()
        .size(px(18.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(999.))
        .border_1()
        .border_color(cx.theme().border)
        .child(svg().path(mark).size(px(10.)).text_color(color))
        .into_any_element()
}

fn line(id: &'static str, text: String, cx: &App) -> AnyElement {
    let tone = cx.theme().muted_foreground;
    issue_line(id, text, tone, cx)
}

// One sentence under a sign-in: what is off, or what failed, at the row's own inset.
fn issue_line(id: &'static str, text: String, tone: Hsla, cx: &App) -> AnyElement {
    div()
        .id(id)
        .ui_container()
        .px(px(space(SpaceStep::Sm, cx)))
        .pb(px(space(SpaceStep::Xs, cx)))
        .type_caption(cx)
        .text_color(tone)
        .child(text)
        .into_any_element()
}

/// An 11-point mono label, the tone its meaning carries.
fn mono(text: String, tone: Hsla, cx: &App) -> AnyElement {
    div()
        .type_caption(cx)
        .font_family(cx.theme().mono_font_family.clone())
        .text_color(tone)
        .child(text)
        .into_any_element()
}

/// A limit's length in words: `5h` is `5 hours`, `7d` is `Week`, `7d · Fable` is
/// `Week · Fable`. A limit kagan cannot read stays as the provider wrote it.
pub(super) fn limit_words(label: &str) -> String {
    let (base, scope) = label
        .split_once(" · ")
        .map_or((label, None), |(base, scope)| (base, Some(scope)));
    let words = match base {
        "1d" | "24h" => "Day".to_owned(),
        "7d" | "168h" => "Week".to_owned(),
        "30d" | "720h" => "Month".to_owned(),
        other => hours(other).unwrap_or_else(|| other.to_owned()),
    };
    match scope {
        Some(scope) => format!("{words} · {scope}"),
        None => words,
    }
}

fn hours(label: &str) -> Option<String> {
    let hours: u32 = label.strip_suffix('h')?.parse().ok()?;
    Some(match hours {
        1 => "1 hour".to_owned(),
        hours => format!("{hours} hours"),
    })
}

fn absolute_reset(at: i64) -> String {
    reset_text(at, jiff::tz::TimeZone::system())
}

fn reset_text(at: i64, zone: jiff::tz::TimeZone) -> String {
    jiff::Timestamp::from_second(at).map_or_else(
        |_| "at an unknown time".to_owned(),
        |time| {
            time.to_zoned_datetime(zone)
                .strftime("%b %-d, %-I:%M %p")
                .to_string()
        },
    )
}

#[cfg(test)]
#[path = "usage_test.rs"]
mod usage_test;

fn title_case(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}
