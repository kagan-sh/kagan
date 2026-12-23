use crate::design::note::ComposerNote;
use crate::kagan::chat::view::{ChatRequest, ChatView};
use gpui::{App, Context, Window};
use kg_core::Workspace;
use kg_domain::{Link, Op, OpResult, ThreadOp};

impl ChatView {
    pub(in crate::kagan::chat) fn continue_from(
        &mut self,
        reply: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = self.thread.clone();
        self.run(
            Op::Thread(ThreadOp::Continue {
                id,
                after: Some(reply),
                title: None,
            }),
            window,
            cx,
            |this, result, _, cx| match result {
                Ok(OpResult::Thread(record)) => {
                    this.notice = None;
                    cx.emit(ChatRequest::Select(record.id));
                }
                Ok(_) => {}
                Err(error) => this.notice = Some(ComposerNote::failed(format!("{error}"))),
            },
        );
    }

    fn has_fork_point(&self, seq: u64, cx: &App) -> bool {
        let Some(thread) = Workspace::global(cx).read(cx).thread(&self.thread) else {
            return false;
        };
        match thread.read(cx).forks() {
            kg_domain::Forks::Session { before } => before.contains(&seq),
            kg_domain::Forks::None => false,
        }
    }

    fn is_acp_thread(&self, cx: &App) -> bool {
        Workspace::global(cx)
            .read(cx)
            .thread(&self.thread)
            .is_some_and(|thread| thread.read(cx).record().link == Link::Acp)
    }

    fn is_fork_session(&self, cx: &App) -> bool {
        Workspace::global(cx)
            .read(cx)
            .thread(&self.thread)
            .is_some_and(|thread| {
                matches!(thread.read(cx).forks(), kg_domain::Forks::Session { .. })
            })
    }

    fn thread_busy(&self, cx: &App) -> bool {
        Workspace::global(cx)
            .read(cx)
            .thread(&self.thread)
            .is_some_and(|thread| thread.read(cx).busy())
    }

    fn queue_empty(&self, cx: &App) -> bool {
        Workspace::global(cx)
            .read(cx)
            .queued(&self.thread)
            .is_empty()
    }

    pub(in crate::kagan::chat) fn can_edit(
        &self,
        seq: u64,
        role: kg_domain::Role,
        cx: &App,
    ) -> bool {
        if role != kg_domain::Role::User || self.archived(cx) || !self.is_acp_thread(cx) {
            return false;
        }
        self.transcript
            .messages
            .iter()
            .any(|message| message.key == seq && message.role == kg_domain::Role::User)
    }

    pub(in crate::kagan::chat) fn continue_after(&self, seq: u64, cx: &App) -> Option<u64> {
        if self.archived(cx) || !self.is_acp_thread(cx) {
            return None;
        }
        let next = self
            .transcript
            .messages
            .iter()
            .filter(|message| message.key > seq && message.role == kg_domain::Role::User)
            .map(|message| message.key)
            .min()?;
        if !self.has_fork_point(next, cx) && self.is_fork_session(cx) {
            return None;
        }
        Some(next)
    }

    pub(in crate::kagan::chat) fn can_continue_here(&self, seq: u64, cx: &App) -> bool {
        if self.archived(cx) || !self.is_acp_thread(cx) {
            return false;
        }
        if self.continue_after(seq, cx).is_some() {
            return true;
        }
        let tail = !self
            .transcript
            .messages
            .iter()
            .any(|message| message.key > seq && message.role == kg_domain::Role::User);
        tail && !self.thread_busy(cx) && self.queue_empty(cx)
    }
}
