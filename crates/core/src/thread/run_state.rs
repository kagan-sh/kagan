use kg_domain::ThreadId;
use kg_terminal::{Finished, Terminal, View};

use crate::end::{End, Loss};
use crate::runtime::RuntimeTask;

/// Everything the workspace keeps for one thread's program. Forgetting the thread is one `remove`.
#[derive(Default)]
pub(crate) struct Run {
    pub(crate) shown: Option<Shown>,
    pub(crate) acp: Option<crate::thread::acp::Acp>,
    pub(crate) acp_task: Option<RuntimeTask<()>>,
    pub(crate) chunk_status: Option<std::sync::Arc<crate::thread::acp::ChunkStatus>>,
    pub(crate) extras: Extras,
    pub(crate) size: Option<(u16, u16)>,
    pub(crate) started_seq: Option<u64>,
    /// Whether the run's settled screen was already offered to the store.
    pub(crate) saved: bool,
    pub(crate) end: Option<End>,
    pub(crate) loss: Option<Loss>,
    /// The program was asked to stop, and why. Quit skips `turn.ended` only.
    pub(crate) stopping: Option<StopReason>,
    pub(crate) stops: u64,
    /// Its exit is queued for the request loop, so the watcher reports each once.
    pub(crate) exiting: bool,
    /// Lines for this thread's parent wait until this instant, so they do not land mid-keystroke.
    pub(crate) held_until: Option<std::time::Instant>,
    /// Lines queued for this thread, by child, to type into it once it is idle.
    pub(crate) notes: std::collections::BTreeMap<ThreadId, String>,
    /// Messages the person sent while a reply ran, sent one at a time when it ends.
    pub(crate) queue: crate::thread::queue::Queue,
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

    pub(super) fn running(&self) -> Option<&Terminal> {
        match self {
            Self::Running(terminal) => Some(terminal),
            Self::Ended(_) => None,
        }
    }
}

/// The shells a person opened beside one thread's program. `last` only grows, so a number is never reused.
#[derive(Default)]
pub(crate) struct Extras {
    pub(super) open: Vec<(u32, Terminal)>,
    pub(super) last: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StopReason {
    Stop,
    Quit,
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
