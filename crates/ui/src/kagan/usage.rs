//! The provider usage button in the sidebar footer and its popover (decision 268, C38). The window
//! only shows what the `Op` returns; the popover refreshes itself while it is open.

use std::time::Duration;

use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::{Anchor, AnyElement, App, Context, Entity, IntoElement, Task, Window};
use kg_core::Workspace;
use kg_domain::{
    Op, OpError, OpResult, ProjectId, Run, ThreadOp, UsageOp, UsageProvider, UsageView,
};

use super::controls::control;
use crate::ui_registry::Facts;
use view::panel;

mod view;

const FRESH_FOR: Duration = Duration::from_secs(120);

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

#[cfg(test)]
#[path = "usage_test.rs"]
mod usage_test;
