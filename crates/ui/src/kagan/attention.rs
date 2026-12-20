use crate::theme::Tone;
use gpui::{App, AppContext as _, Context, Entity, Global, Subscription, Task};
use kg_core::{Workspace, WorkspaceEvent};
use kg_domain::{EventKind, PendingInteraction, Thread, ThreadIndicator};

pub(crate) struct Attention {
    pub(crate) questions: Vec<PendingInteraction>,
    loading: bool,
    reload: bool,
    load: Task<()>,
    _workspace: Subscription,
}
struct AttentionGlobal(Entity<Attention>);
impl Global for AttentionGlobal {}
pub(crate) fn global(cx: &App) -> Entity<Attention> {
    cx.global::<AttentionGlobal>().0.clone()
}
pub(super) fn refreshes(event: &WorkspaceEvent) -> bool {
    match event {
        WorkspaceEvent::Changed | WorkspaceEvent::Waiting(_) => true,
        WorkspaceEvent::Event { event, .. } => {
            matches!(
                &event.kind,
                EventKind::Answered { .. }
                    | EventKind::Commands { .. }
                    | EventKind::Deleted
                    | EventKind::Rewound { .. }
                    | EventKind::Stopped
                    | EventKind::Exited { .. }
                    | EventKind::Failed { .. }
                    | EventKind::TurnEnded { .. }
            ) || matches!(&event.kind, EventKind::Tool(call) if call.approval.is_some())
        }
        _ => false,
    }
}

pub(crate) fn init(cx: &mut App) {
    let workspace = Workspace::global(cx);
    let attention = cx.new(|cx: &mut Context<Attention>| {
        let watch = cx.subscribe(&workspace, |this, _, event, cx| {
            if refreshes(event) {
                this.load(cx);
            }
        });
        let mut this = Attention {
            questions: Vec::new(),
            loading: false,
            reload: false,
            load: Task::ready(()),
            _workspace: watch,
        };
        this.load(cx);
        this
    });
    cx.set_global(AttentionGlobal(attention));
}
impl Attention {
    pub(crate) fn needs_you(&self, thread: &Thread) -> bool {
        thread.unread()
            || self
                .questions
                .iter()
                .any(|question| question.thread_id == thread.id)
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        if self.loading {
            self.reload = true;
            return;
        }
        self.loading = true;
        let query = Workspace::global(cx).read(cx).active_pending_interactions();
        self.load = cx.spawn(async move |this, cx| {
            let result = query.await;
            _ = this.update(cx, |this, cx| {
                this.loading = false;
                if let Some(questions) = result
                    && this.questions != questions
                {
                    this.questions = questions;
                    cx.notify();
                }
                if std::mem::take(&mut this.reload) {
                    this.load(cx);
                }
            });
        });
    }
}

#[cfg(any(target_os = "macos", test))]
pub(crate) fn count(cx: &App) -> usize {
    Workspace::global(cx).read(cx).needs_count(cx)
}

pub(crate) fn tone(indicator: ThreadIndicator) -> Tone {
    match indicator {
        ThreadIndicator::Needs => Tone::Needs,
        ThreadIndicator::Failed => Tone::Failed,
        ThreadIndicator::Working => Tone::Busy,
        ThreadIndicator::Ended => Tone::Ended,
        ThreadIndicator::Unread => Tone::Done,
        ThreadIndicator::Idle => Tone::Idle,
    }
}

#[cfg(test)]
#[path = "attention_test.rs"]
mod tests;
