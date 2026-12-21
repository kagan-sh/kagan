use kg_domain::{Environment, Event, PendingInteraction, Project, Thread, ThreadId};
use serde::Serialize;

#[derive(Serialize)]
#[serde(tag = "type", content = "payload", rename_all = "snake_case")]
pub(super) enum WireFrame<'a> {
    Snapshot {
        generation: u64,
        projects: &'a [Project],
        threads: &'a [Thread],
        environments: &'a [Environment],
        pending: &'a [PendingInteraction],
    },
    Event(WireEvent<'a>),
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(super) enum WireEvent<'a> {
    WorkspaceChanged {
        generation: u64,
        projects: &'a [Project],
        threads: &'a [Thread],
        environments: &'a [Environment],
    },
    PendingChanged {
        pending: &'a [PendingInteraction],
    },
    ThreadEvent {
        thread_id: &'a ThreadId,
        event: &'a Event,
    },
    ScreenDirty {
        thread_id: &'a ThreadId,
    },
}
