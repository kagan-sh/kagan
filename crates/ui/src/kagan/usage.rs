//! The provider usage button in the sidebar footer and its popover (decision 268, C38). The window
//! only shows what the `Op` returns; the popover refreshes itself while it is open.

use std::time::Duration;

use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::{
    Anchor, AnyElement, App, Context, Entity, IntoElement, ScrollHandle, Task, Window, actions,
};
use kg_core::Workspace;
use kg_domain::{
    Op, OpError, OpResult, ProjectId, Run, ThreadOp, UsageOp, UsageProvider, UsageView,
};

use super::controls::control;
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
    let open = usage.read(cx).card.open();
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
    .into_any_element()
}

#[cfg(test)]
#[path = "usage_test.rs"]
mod usage_test;
