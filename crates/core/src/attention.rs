use kg_domain::{NotifyLevel, NotifyReason, Thread as ThreadRecord, ThreadId};

use crate::bus::WorkspaceEvent;
use crate::workspace::Workspace;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Attention {
    Thread {
        thread_id: ThreadId,
        title: String,
        reason: NotifyReason,
    },
    AutomationPaused {
        name: String,
        reason: String,
    },
}

#[must_use]
pub fn attention(
    event: &WorkspaceEvent,
    thread: Option<&ThreadRecord>,
    global: NotifyLevel,
) -> Option<Attention> {
    match event {
        WorkspaceEvent::Notice(thread_id, reason) => {
            let thread = thread.filter(|thread| &thread.id == thread_id)?;
            thread
                .notify
                .posts(global, *reason)
                .then(|| Attention::Thread {
                    thread_id: thread_id.clone(),
                    title: thread.title.clone(),
                    reason: *reason,
                })
        }
        WorkspaceEvent::AutomationPaused(name, reason) => Some(Attention::AutomationPaused {
            name: name.clone(),
            reason: reason.clone(),
        }),
        _ => None,
    }
}

impl Workspace {
    #[must_use]
    pub fn attention(&self, event: &WorkspaceEvent, global: NotifyLevel) -> Option<Attention> {
        let thread = match event {
            WorkspaceEvent::Notice(thread_id, _) => self
                .threads
                .get(thread_id)
                .map(crate::workspace::entity::Thread::record),
            _ => None,
        };
        attention(event, thread, global)
    }
}
