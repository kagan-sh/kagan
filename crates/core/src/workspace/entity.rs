use std::sync::Arc;

use crate::thread::turn_state::{Source, TurnState};

#[derive(Clone, Debug)]
pub struct Project {
    pub(crate) record: kg_domain::Project,
}

impl Project {
    #[must_use]
    pub fn record(&self) -> &kg_domain::Project {
        &self.record
    }
}

#[derive(Clone, Debug)]
pub struct Environment {
    pub(crate) record: kg_domain::Environment,
}

impl Environment {
    #[must_use]
    pub fn record(&self) -> &kg_domain::Environment {
        &self.record
    }
}

#[derive(Clone, Debug)]
pub struct Thread {
    pub(crate) record: kg_domain::Thread,
    pub(crate) busy: bool,
    /// The turn of the current run. Stays open after Stop clears `busy`, until the turn's end is
    /// written, so a spinner that is still up does not open a second turn.
    pub(crate) turn: TurnState,
    pub(crate) instruct: Option<String>,
    pub(crate) forks: kg_domain::Forks,
    pub(crate) resting: bool,
    pub(crate) wake: Arc<tokio::sync::Mutex<()>>,
    pub(crate) sends: Arc<tokio::sync::Mutex<()>>,
    pub(crate) event_writer: Arc<tokio::sync::Mutex<()>>,
}

impl Thread {
    #[must_use]
    pub fn record(&self) -> &kg_domain::Thread {
        &self.record
    }

    #[must_use]
    pub fn busy(&self) -> bool {
        self.busy
    }

    pub(crate) fn new(record: kg_domain::Thread) -> Self {
        Self {
            record,
            busy: false,
            turn: TurnState::new(Source::Undecided),
            instruct: None,
            forks: kg_domain::Forks::None,
            resting: false,
            wake: Arc::new(tokio::sync::Mutex::new(())),
            sends: Arc::new(tokio::sync::Mutex::new(())),
            event_writer: Arc::new(tokio::sync::Mutex::new(())),
        }
    }

    #[must_use]
    pub fn forks(&self) -> &kg_domain::Forks {
        &self.forks
    }

    #[must_use]
    pub fn running(&self) -> bool {
        self.record.status.running()
    }
}

#[cfg(any(test, feature = "test"))]
impl Thread {
    pub fn read<C: ?Sized>(&self, _cx: &C) -> &Self {
        self
    }
    pub fn read_with<C: ?Sized, R>(&self, cx: &C, read: impl FnOnce(&Self, &C) -> R) -> R {
        read(self, cx)
    }
}

#[cfg(any(test, feature = "test"))]
impl Project {
    pub fn read<C: ?Sized>(&self, _cx: &C) -> &Self {
        self
    }
}

#[cfg(any(test, feature = "test"))]
impl Environment {
    pub fn read<C: ?Sized>(&self, _cx: &C) -> &Self {
        self
    }
}
