use kg_domain::{
    Attachment, Conversation, Cursor as DomainCursor, EventKind, MessageOrigin,
    PendingInteractionId, QueuedMessage, ThreadId, Timestamp,
};
use kg_terminal::{Finished, Terminal, View};

use crate::end::{End, Loss};
use crate::environment::types::Prepared;
use crate::runtime::RuntimeTask;
use crate::thread::acp::map::Cursor as MapCursor;
use crate::thread::acp::wire::ContentBlock;

/// Everything the workspace keeps for one thread's program. Forgetting the thread is one `remove`.
#[derive(Default)]
pub(crate) struct Run {
    pub(crate) shown: Option<Shown>,
    pub(crate) acp: Option<Acp>,
    pub(crate) acp_task: Option<gpui::Task<()>>,
    pub(crate) extras: Extras,
    pub(crate) size: Option<(u16, u16)>,
    pub(crate) started_seq: Option<u64>,
    /// Whether the run's settled screen was already offered to the store.
    pub(crate) saved: bool,
    pub(crate) end: Option<End>,
    pub(crate) loss: Option<Loss>,
    /// The program was asked to stop, and why. Quit skips `turn.ended` only.
    pub(crate) stopping: Option<StopReason>,
    /// Its exit is queued for the request loop, so the watcher reports each once.
    pub(crate) exiting: bool,
    /// Lines for this thread's parent wait until this instant, so they do not land mid-keystroke.
    pub(crate) held_until: Option<std::time::Instant>,
    /// Lines queued for this thread, by child, to type into it once it is idle.
    pub(crate) notes: std::collections::BTreeMap<ThreadId, String>,
    /// Messages the person sent while a reply ran, sent one at a time when it ends.
    pub(crate) queue: Queue,
}

impl Run {
    pub(crate) fn begin(&mut self, seq: u64) {
        self.started_seq = Some(seq);
        self.saved = false;
        self.loss = None;
        self.end = None;
    }

    pub(crate) fn unsaved(&self) -> Option<u64> {
        if matches!(self.shown, Some(Shown::Ended(_))) && !self.saved {
            self.started_seq
        } else {
            None
        }
    }

    /// Past the archive grace: drops the screen an ended program left and ends the extra terminals,
    /// keeping their numbers so none is reused. Returns whether any extra terminal ended.
    pub(crate) fn release(&mut self) -> bool {
        if matches!(self.shown, Some(Shown::Ended(_))) {
            self.shown = None;
            self.loss = None;
        }
        !std::mem::take(&mut self.extras.open).is_empty()
    }
}

/// A thread's terminal: the program while it runs, or the screen it left when it ended.
pub(crate) enum Shown {
    Running(Box<Terminal>),
    Ended(Finished),
}

impl Shown {
    pub(crate) fn view(&self) -> &View {
        match self {
            Self::Running(terminal) => terminal.view(),
            Self::Ended(finished) => finished.view(),
        }
    }

    pub(crate) fn running(&self) -> Option<&Terminal> {
        match self {
            Self::Running(terminal) => Some(terminal),
            Self::Ended(_) => None,
        }
    }
}

pub(crate) struct Watch {
    pub(crate) tx: async_channel::Sender<()>,
    pub(crate) rx: async_channel::Receiver<()>,
    #[cfg(any(test, feature = "test"))]
    pub(crate) ticks: usize,
}

impl Watch {
    pub(crate) fn new() -> Self {
        let (tx, rx) = async_channel::bounded(1);
        Self {
            tx,
            rx,
            #[cfg(any(test, feature = "test"))]
            ticks: 0,
        }
    }

    pub(crate) fn wake(&self) {
        let _ = self.tx.try_send(());
    }
}

/// The shells a person opened beside one thread's program. `last` only grows, so a number is never reused.
#[derive(Default)]
pub(crate) struct Extras {
    pub(crate) open: Vec<(u32, Terminal)>,
    pub(crate) last: u32,
}

pub(crate) struct PreparedRun {
    pub(crate) thread_id: ThreadId,
    pub(crate) project: kg_domain::Project,
    pub(crate) environment: Prepared,
    pub(crate) title: String,
    pub(crate) title_locked: bool,
    pub(crate) program: String,
    pub(crate) link: kg_domain::Link,
    pub(crate) visibility: kg_domain::Visibility,
    pub(crate) parent_thread_id: Option<ThreadId>,
    pub(crate) quiet: bool,
    pub(crate) lifecycle_owner_thread_id: Option<ThreadId>,
    pub(crate) metadata: Option<kg_domain::Metadata>,
    pub(crate) seed: Option<kg_store::Seed>,
    pub(crate) seed_notice: Option<EventKind>,
}

impl PreparedRun {
    pub(crate) fn thread_id(&self) -> &ThreadId {
        &self.thread_id
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StopReason {
    Stop,
    Quit,
}

pub(crate) const LIMIT: usize = 32;

/// What a thread holds until its reply ends, oldest first. A row's id is never reused while it or
/// a later row is kept.
#[derive(Default)]
pub(crate) struct Queue {
    pub(crate) next: u64,
    pub(crate) rows: Vec<QueuedMessage>,
    pub(crate) state: DrainState,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DrainState {
    #[default]
    Idle,
    Draining,
    Sending,
    Held,
}

pub(crate) enum Next {
    Row(QueuedMessage),
    Empty,
    Busy,
}

#[derive(Clone, Copy)]
pub(crate) enum At {
    End,
    Front,
}

impl Queue {
    pub(crate) fn rows(&self) -> &[QueuedMessage] {
        &self.rows
    }

    pub(crate) fn draining(&self) -> bool {
        self.state != DrainState::Idle
    }

    pub(crate) fn restored(&mut self, row: QueuedMessage) {
        self.next = self.next.max(row.id);
        self.rows.push(row);
    }

    pub(crate) fn hold(
        &mut self,
        text: String,
        attachments: Vec<kg_domain::Attachment>,
        origin: Option<MessageOrigin>,
        at: At,
    ) -> Option<u64> {
        if self.rows.len() >= LIMIT {
            return None;
        }
        self.next += 1;
        let row = QueuedMessage {
            id: self.next,
            text,
            attachments,
            origin,
        };
        match at {
            At::End => self.rows.push(row),
            At::Front => self.rows.insert(0, row),
        }
        Some(self.next)
    }

    pub(crate) fn set(&mut self, id: u64, text: String) -> bool {
        match self.rows.iter_mut().find(|row| row.id == id) {
            Some(row) => {
                row.text = text;
                true
            }
            None => false,
        }
    }

    pub(crate) fn take(&mut self, id: u64) -> Option<(usize, QueuedMessage)> {
        let at = self.rows.iter().position(|row| row.id == id)?;
        Some((at, self.rows.remove(at)))
    }

    pub(crate) fn take_for_send(&mut self, id: u64) -> Option<(usize, QueuedMessage)> {
        let taken = self.take(id)?;
        self.state = DrainState::Sending;
        Some(taken)
    }

    pub(crate) fn insert(&mut self, at: usize, row: QueuedMessage) {
        self.rows.insert(at.min(self.rows.len()), row);
    }

    pub(crate) fn promote(&mut self, id: u64) -> bool {
        match self.take(id) {
            Some((_, row)) => {
                self.rows.insert(0, row);
                true
            }
            None => false,
        }
    }

    pub(crate) fn begin_drain(&mut self) {
        self.state = if self.rows.is_empty() {
            DrainState::Idle
        } else {
            DrainState::Draining
        };
    }

    pub(crate) fn take_front(&mut self) -> Next {
        if self.state == DrainState::Sending || self.state == DrainState::Held {
            return Next::Busy;
        }
        if self.rows.is_empty() {
            self.state = DrainState::Idle;
            return Next::Empty;
        }
        self.state = DrainState::Sending;
        Next::Row(self.rows.remove(0))
    }

    pub(crate) fn release(&mut self) {
        self.state = DrainState::Idle;
    }
}

#[derive(Clone)]
pub(crate) struct Raised {
    pub(crate) id: PendingInteractionId,
    pub(crate) thread_id: ThreadId,
    pub(crate) asked_at: Timestamp,
    pub(crate) attention_before: Timestamp,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct FileSupport {
    pub(crate) images: bool,
    pub(crate) embedded: bool,
}

#[derive(Debug)]
pub(crate) enum AcpCommand {
    Prompt(Vec<ContentBlock>),
    Cancel,
    SetOption { option: String, value: String },
}

#[derive(Debug)]

pub(crate) enum EditOutcome {
    Opened,
    FailedBeforeRewind(String),
    FailedAfterRewind(String),
}

pub(crate) struct Edit {
    pub(crate) source: Conversation,
    pub(crate) cursor: Option<DomainCursor>,
    pub(crate) history: String,
    pub(crate) seq: u64,
    pub(crate) text: String,
    pub(crate) attachments: Vec<Attachment>,
    pub(crate) opened: async_channel::Sender<EditOutcome>,
}

pub(crate) struct Acp {
    pub(crate) commands: async_channel::Sender<AcpCommand>,
    pub(crate) raised: Vec<Raised>,
    // The capabilities the agent advertised, once its session opened: before that nothing is
    // known, and a prompt with files waits rather than claiming the agent cannot take them.
    pub(crate) files: Option<FileSupport>,
    // The session's request carried the note; before it opens, the `kg mcp` server keeps it.
    pub(crate) note: bool,
    pub(crate) edit: Option<Edit>,
    pub(crate) placed: std::collections::HashMap<String, u64>,
    pub(crate) prompted: Option<u64>,
    pub(crate) unplaced: Option<MapCursor>,
    pub(crate) _connection: RuntimeTask<()>,
}

impl Acp {
    pub(crate) fn send(&self, command: AcpCommand) -> bool {
        self.commands.try_send(command).is_ok()
    }

    pub(crate) fn editing(&self) -> bool {
        self.edit.is_some()
    }

    #[cfg(test)]
    pub(crate) fn close(&self) {
        self.commands.close();
    }
}

pub(crate) enum Open {
    Stored,
    Edit(Edit),
}
