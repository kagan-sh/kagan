use std::{
    fmt,
    sync::{
        Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering},
    },
};

use kg_domain::{Event, OpResult, PendingInteraction, ThreadId};
use kg_protocol::{ClientFrame, DeviceScope, GridSnapshot, HostId, NotificationEvent};
use serde_json::Value;
use tokio::{
    sync::{broadcast, oneshot, watch},
    time::Instant,
};

use crate::{
    error::ClientError,
    noise::StoredConfig,
    state::{ClientState, ConnectionState, connection_from_tag, connection_tag},
};

#[derive(Clone, Copy)]
pub(crate) struct SessionAuth {
    pub(crate) host_id: HostId,
    pub(crate) handshake_hash: [u8; 32],
    pub(crate) scope: Option<DeviceScope>,
}

pub(crate) struct ClientInner {
    pub(crate) config: StoredConfig,
    pub(crate) next_id: AtomicU64,
    pub(crate) state: Mutex<ClientState>,
    pub(crate) events: broadcast::Sender<ClientEvent>,
    pub(crate) shutdown: watch::Sender<bool>,
    pub(crate) connected: AtomicBool,
    pub(crate) connection: AtomicU8,
    pub(crate) session: Mutex<Option<SessionAuth>>,
}

impl ClientInner {
    pub(crate) fn set_connection(&self, state: ConnectionState) {
        self.connected
            .store(state == ConnectionState::Connected, Ordering::Release);
        self.connection
            .store(connection_tag(state), Ordering::Release);
    }

    pub(crate) fn connection_state(&self) -> ConnectionState {
        connection_from_tag(self.connection.load(Ordering::Acquire))
    }

    pub(crate) fn next_id(&self) -> u64 {
        self.next_id.fetch_add(1, Ordering::Relaxed)
    }

    pub(crate) fn lock_state(&self) -> MutexGuard<'_, ClientState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn lock_session(&self) -> MutexGuard<'_, Option<SessionAuth>> {
        self.session
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ClientEvent {
    Connected {
        host_id: String,
        generation: u64,
    },
    Disconnected {
        reason: String,
    },
    Snapshot {
        generation: u64,
    },
    Workspace {
        generation: u64,
        delta: bool,
    },
    Resynced {
        generation: u64,
    },
    Lagged {
        skipped: u64,
    },
    StreamLagged {
        skipped: u64,
    },
    ThreadEvent {
        thread_id: ThreadId,
        event: Box<Event>,
    },
    Terminal {
        thread_id: ThreadId,
        terminal: Option<u32>,
        version: u64,
        full: bool,
    },
    ScreenDirty {
        thread_id: ThreadId,
        terminal: Option<u32>,
    },
    Pending {
        pending: Vec<PendingInteraction>,
    },
    Notification(NotificationEvent),
    Preference {
        key: String,
        value: Value,
    },
    Waiting {
        id: u64,
        question: String,
    },
}

#[derive(Debug)]
pub struct EventStream {
    receiver: broadcast::Receiver<ClientEvent>,
}

impl EventStream {
    pub(crate) fn new(receiver: broadcast::Receiver<ClientEvent>) -> Self {
        Self { receiver }
    }

    #[must_use]
    pub async fn recv(&mut self) -> Option<ClientEvent> {
        match self.receiver.recv().await {
            Ok(event) => Some(event),
            Err(broadcast::error::RecvError::Lagged(skipped)) => {
                Some(ClientEvent::StreamLagged { skipped })
            }
            Err(broadcast::error::RecvError::Closed) => None,
        }
    }
}

impl fmt::Display for ClientEvent {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{self:?}")
    }
}

pub(crate) enum Command {
    Request {
        id: u64,
        frame: Box<ClientFrame>,
        reply: oneshot::Sender<Result<OpResult, ClientError>>,
    },
    GridRequest {
        id: u64,
        thread_id: ThreadId,
        terminal: Option<u32>,
        reply: oneshot::Sender<Result<Option<GridSnapshot>, ClientError>>,
    },
    SubscribeThread {
        thread_id: ThreadId,
        since_seq: Option<u64>,
    },
    SubscribeTerminal {
        thread_id: ThreadId,
        terminal: Option<u32>,
    },
    UnsubscribeThread {
        thread_id: ThreadId,
    },
    UnsubscribeTerminal {
        thread_id: ThreadId,
        terminal: Option<u32>,
    },
    Reconnect,
    Suspend,
    Resume,
}

#[derive(Clone, Copy)]
pub(crate) enum Failure {
    Disconnected,
    Closed,
    Timeout,
    QueueFull,
}

impl Failure {
    pub(crate) fn error(self) -> ClientError {
        match self {
            Self::Disconnected => ClientError::Disconnected,
            Self::Closed => ClientError::Closed,
            Self::Timeout => ClientError::Timeout,
            Self::QueueFull => ClientError::QueueFull,
        }
    }
}

pub(crate) enum Outstanding {
    Op {
        reply: oneshot::Sender<Result<OpResult, ClientError>>,
        sent: bool,
        replayable: bool,
        deadline: Instant,
    },
    Grid {
        thread_id: ThreadId,
        terminal: Option<u32>,
        reply: Option<oneshot::Sender<Result<Option<GridSnapshot>, ClientError>>>,
        sent: bool,
        deadline: Instant,
    },
}

impl Outstanding {
    pub(crate) fn sent(&self) -> bool {
        match self {
            Self::Op { sent, .. } | Self::Grid { sent, .. } => *sent,
        }
    }

    pub(crate) fn replayable(&self) -> bool {
        match self {
            Self::Op { replayable, .. } => *replayable,
            Self::Grid { .. } => true,
        }
    }

    pub(crate) fn deadline(&self) -> Instant {
        match self {
            Self::Op { deadline, .. } | Self::Grid { deadline, .. } => *deadline,
        }
    }

    pub(crate) fn mark_sent(&mut self) {
        match self {
            Self::Op { sent, .. } | Self::Grid { sent, .. } => *sent = true,
        }
    }

    pub(crate) fn fail(self, failure: Failure) {
        match self {
            Self::Op { reply, .. } => {
                let _ = reply.send(Err(failure.error()));
            }
            Self::Grid { reply, .. } => {
                if let Some(reply) = reply {
                    let _ = reply.send(Err(failure.error()));
                }
            }
        }
    }
}
