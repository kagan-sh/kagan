use gpui::{AsyncApp, Entity, WeakEntity};
use kg_domain::{OpError, ThreadId};

use super::Workspace;
use crate::common::{closed, missing};
use crate::host::database::Result;
use crate::thread::turn_state::{Source, TurnState};

#[derive(Debug)]
pub struct Project {
    pub(crate) record: kg_domain::Project,
}

impl Project {
    #[must_use]
    pub fn record(&self) -> &kg_domain::Project {
        &self.record
    }
}

#[derive(Debug)]
pub struct Environment {
    pub(crate) record: kg_domain::Environment,
}

impl Environment {
    #[must_use]
    pub fn record(&self) -> &kg_domain::Environment {
        &self.record
    }
}

#[derive(Debug)]
pub struct Thread {
    pub(crate) record: kg_domain::Thread,
    pub(crate) busy: bool,
    /// The turn of the current run. Stays open after Stop clears `busy`, until the turn's end is
    /// written, so a spinner that is still up does not open a second turn.
    pub(crate) turn: TurnState,
    pub(crate) instruct: Option<String>,
    pub(crate) forks: kg_domain::Forks,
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

pub(crate) fn thread(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    cx: &mut AsyncApp,
) -> Result<Entity<Thread>> {
    this.update(cx, |workspace, _| workspace.threads.get(id).cloned())
        .map_err(closed)?
        .ok_or_else(|| missing("thread", id))
}

pub(crate) fn link(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    cx: &mut AsyncApp,
) -> Result<kg_domain::Link> {
    Ok(thread(this, id, cx)?.read_with(cx, |thread, _| thread.record.link))
}

pub(crate) fn thread_folder(
    this: &WeakEntity<Workspace>,
    thread: &Entity<Thread>,
    cx: &mut AsyncApp,
) -> Result<std::path::PathBuf> {
    let environment = thread.read_with(cx, |thread, _| thread.record.environment_id.clone());
    this.update(cx, |workspace, cx| {
        environment
            .as_ref()
            .and_then(|id| workspace.environments.get(id))
            .map(|environment| environment.read(cx).record.path.clone())
    })
    .map_err(closed)?
    .ok_or_else(|| OpError::Invalid("the thread has no folder".into()))
}
