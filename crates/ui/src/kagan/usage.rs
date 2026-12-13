use std::time::Duration;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::{Icon, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, App, Context, Entity, IntoElement, ParentElement as _, ScrollHandle,
    SharedString, Styled as _, Task, Window, actions, div, px, relative,
};
use kg_core::Workspace;
use kg_domain::{
    Op, OpError, OpResult, ProjectId, Run, ThreadOp, UsageOp, UsageProvider, UsageStatus, UsageView,
};

use super::controls::{control, tip};
use crate::theme::{SpaceStep, Tone, TypeScale as _, fixed, radius, space};
use crate::ui_registry::Facts;
use view::panel;

mod limit;
mod view;

pub(crate) const CONTEXT: &str = "UsageCard";
const FRESH_FOR: Duration = Duration::from_secs(120);

// Tab and Shift-Tab walk the popover's own controls and stop there, so the window behind the card
// is never reached. The bindings live with the app's keys, as the command list's do.
actions!(usage, [Next, Previous]);

// The card's own state: closed, just opened (so the next frame hands the keyboard over), or open.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Card {
    #[default]
    Closed,
    Opening,
    Open,
}

impl Card {
    fn open(self) -> bool {
        self != Self::Closed
    }
}

#[derive(Default)]
pub(crate) struct Usage {
    enabled: bool,
    card: Card,
    view: Option<UsageView>,
    failure: Option<String>,
    loading: bool,
    // The reading in flight, and the sign-in a door started. They are separate slots so one
    // cannot drop the other's task and cancel it.
    reading: Option<Task<()>>,
    door: Option<Task<()>>,
    timer: Option<Task<()>>,
    // The list's own scroll port, so its rows end before the same gutter as the thread list.
    scroll: ScrollHandle,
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

    pub(super) fn max_percent(&self) -> Option<f32> {
        let view = self.view.as_ref()?;
        view.accounts
            .iter()
            .filter(|account| matches!(account.status, UsageStatus::Ok | UsageStatus::Stale))
            .flat_map(|account| account.windows.iter())
            .map(|window| {
                #[expect(
                    clippy::cast_possible_truncation,
                    reason = "a percentage is exact in f32"
                )]
                let pct = window.percent as f32;
                pct
            })
            .reduce(f32::max)
            .map(|pct| pct.clamp(0., 100.))
    }

    pub(crate) fn toggle(&mut self, cx: &mut Context<Self>) {
        if self.enabled {
            let open = !self.card.open();
            self.set_open(open, cx);
        }
    }

    fn set_open(&mut self, open: bool, cx: &mut Context<Self>) {
        self.card = if open { Card::Opening } else { Card::Closed };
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
        self.reading = Some(cx.spawn(async move |this, cx| {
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

    // The card has just opened: the next frame takes the keyboard, and the one after that is a
    // settled card. `true` once.
    fn settle(&mut self) -> bool {
        if self.card == Card::Opening {
            self.card = Card::Open;
            true
        } else {
            false
        }
    }

    // The door an expired sign-in offers: the provider's own sign-in, in a terminal thread of its
    // own, because that is where the provider asks for it.
    fn sign_in(&mut self, provider: UsageProvider, cx: &mut Context<Self>) {
        let program = match provider {
            UsageProvider::Claude => "claude",
            UsageProvider::Codex => "codex login",
            UsageProvider::Agy => "agy login",
        }
        .to_owned();
        let title = format!("Sign in to {}", provider.label());
        let task = Workspace::dispatch(
            Op::Thread(ThreadOp::Run(Box::new(Run {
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
                prompt: None,
                prompt_file: None,
                metadata: None,
            }))),
            cx,
        );
        self.door = Some(cx.spawn(async move |this, cx| {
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
    let state = usage.read(cx);
    let open = state.card.open();
    let max_pct = state.max_percent();
    let owner = usage.clone();
    let content = usage.clone();
    let focus = crate::kagan::tab_stop(window, cx, "usage-focus");
    let label = tip("Provider usage", &crate::kagan::OpenUsage, cx);
    let muted = cx.theme().muted_foreground;
    let track = cx.theme().border;
    let fill = max_pct.map(|pct| {
        if pct >= 80. {
            Tone::Needs.color(cx)
        } else {
            Tone::Done.color(cx)
        }
    });
    let trigger = crate::design::Button::quiet("usage-control", "Usage")
        .tooltip(label.clone())
        .focus(&focus)
        .content(
            h_flex()
                .items_center()
                .gap(px(fixed::GAP_ICON))
                .child(
                    Icon::new(gpui_kit::assets::IconName::ChartPie)
                        .small()
                        .text_color(muted),
                )
                .child(div().type_body(cx).child("Usage"))
                .when_some(max_pct.zip(fill), |row, (pct, fill)| {
                    row.child(
                        div()
                            .w(px(space(SpaceStep::Xl, cx)))
                            .h(px(space(SpaceStep::Xs, cx)))
                            .rounded_full()
                            .bg(track)
                            .overflow_hidden()
                            .child(div().h_full().w(relative(pct / 100.)).bg(fill)),
                    )
                }),
        );
    control(
        "usage",
        Facts {
            focus: Some(focus),
            selected: Some(open),
            hint: Some(SharedString::from(label)),
            ..Facts::button("Usage")
        },
        gpui_kit::component::popover::Popover::new("usage-popover")
            .anchor(Anchor::BottomLeft)
            .trigger(trigger)
            .open(open)
            .on_open_change(move |open, _, cx| {
                owner.update(cx, |usage, cx| usage.set_open(*open, cx));
            })
            .content(move |_, window, cx| {
                control(
                    "usage-panel",
                    Facts {
                        role: gpui_kit::Role::Group,
                        ..Facts::button("Provider usage")
                    },
                    panel(&content, window, cx),
                )
            }),
    )
    .rounded(px(radius(cx)))
    .into_any_element()
}

#[cfg(test)]
#[path = "usage_test.rs"]
mod usage_test;
