use std::collections::HashMap;
use std::fmt;
use std::net::SocketAddr;
#[cfg(unix)]
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::{Arc, RwLock};
use std::time::Instant;

use async_channel::Sender;
use kg_core::{Approval, CoreEventBus, Grid, WorkspaceSnapshot};
use kg_domain::{
    OpError, OpResult, PendingInteraction, ProjectId, QueuedMessage, SavedProgram, Section,
    ThreadId, ThreadRuntime,
};
use kg_protocol::{
    ApprovalReceipt, ClientFrame, CompactGrid, GridSnapshot, HostId, SigningKeypair, Topic,
};
use serde_json::Value;

pub(super) const OUTBOUND: usize = 64;

pub(super) type ReplySender = Sender<Result<OpResult, OpError>>;
pub(super) type ReplyMap = RwLock<HashMap<u64, ReplySender>>;
pub(super) type GridSender = Sender<Result<Option<GridSnapshot>, OpError>>;
pub(super) type GridMap = RwLock<HashMap<u64, GridRequest>>;

pub(super) struct GridRequest {
    pub(super) sender: GridSender,
    pub(super) thread_id: ThreadId,
    pub(super) terminal: Option<u32>,
}

#[derive(Clone, PartialEq, Eq)]
pub enum RemoteTarget {
    Loopback {
        addr: SocketAddr,
        token: Option<String>,
    },
    #[cfg(unix)]
    UnixSocket(PathBuf),
}

impl fmt::Debug for RemoteTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Loopback { addr, token } => f
                .debug_struct("Loopback")
                .field("addr", addr)
                .field("token", &token.as_ref().map(|_| "<redacted>"))
                .finish(),
            #[cfg(unix)]
            Self::UnixSocket(path) => f.debug_tuple("UnixSocket").field(path).finish(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectionState {
    Connecting,
    Connected,
    Reconnecting,
    AuthFailed,
    Closed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TopicSet(Vec<Topic>);

impl Default for TopicSet {
    fn default() -> Self {
        Self::new([
            Topic::Workspace,
            Topic::Interactions,
            Topic::Notifications,
            Topic::Preferences,
        ])
    }
}

impl TopicSet {
    #[must_use]
    pub fn new<I>(topics: I) -> Self
    where
        I: IntoIterator<Item = Topic>,
    {
        let mut deduped = Vec::new();
        for topic in topics {
            if !deduped.contains(&topic) {
                deduped.push(topic);
            }
        }
        Self(deduped)
    }

    #[must_use]
    pub fn topics(&self) -> &[Topic] {
        &self.0
    }
}

#[derive(Clone, Debug, Default)]
pub struct RemoteConfig {
    pub topics: TopicSet,
    pub signing_keypair: Option<Arc<SigningKeypair>>,
    pub pinned_host: Option<HostId>,
}

impl RemoteConfig {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn with_topics(mut self, topics: TopicSet) -> Self {
        self.topics = topics;
        self
    }

    #[must_use]
    pub fn with_identity(mut self, keypair: SigningKeypair, host_id: HostId) -> Self {
        self.signing_keypair = Some(Arc::new(keypair));
        self.pinned_host = Some(host_id);
        self
    }
}

pub(super) struct Connection {
    pub(super) id: u64,
    pub(super) frames: Sender<ClientFrame>,
    shutdown: Arc<dyn Fn() + Send + Sync>,
}

impl Connection {
    pub(super) fn new(
        id: u64,
        frames: Sender<ClientFrame>,
        shutdown: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        Self {
            id,
            frames,
            shutdown: Arc::new(shutdown),
        }
    }

    pub(super) fn shutdown(&self) {
        (self.shutdown)();
    }
}

pub(super) struct GridEntry {
    pub(super) compact: CompactGrid,
    pub(super) grid: Arc<Grid>,
    pub(super) dirty: bool,
}

pub(super) struct RemoteState {
    pub(super) snapshot: Arc<WorkspaceSnapshot>,
    pub(super) host_generation: u64,
    pub(super) ui_revision: u64,
    pub(super) thread_projects: HashMap<ThreadId, ProjectId>,
    pub(super) pending: Vec<PendingInteraction>,
    pub(super) sections: Vec<Section>,
    pub(super) saved_programs: Vec<SavedProgram>,
    pub(super) runtimes: HashMap<ThreadId, ThreadRuntime>,
    pub(super) queued: HashMap<ThreadId, Vec<QueuedMessage>>,
    pub(super) approvals: Vec<Approval>,
    pub(super) grids: HashMap<(ThreadId, Option<u32>), GridEntry>,
}

pub(super) struct RemoteInner {
    pub(super) state: RwLock<RemoteState>,
    pub(super) bus: CoreEventBus,
    pub(super) next_id: AtomicU64,
    pub(super) replies: ReplyMap,
    pub(super) grids: GridMap,
    pub(super) preferences: RwLock<HashMap<String, Value>>,
    pub(super) connection: RwLock<Option<Connection>>,
    pub(super) target: RemoteTarget,
    pub(super) config: RemoteConfig,
    pub(super) closed: AtomicBool,
    pub(super) reconnecting: AtomicBool,
    pub(super) link: AtomicU64,
    pub(super) reconnect_pending: AtomicBool,
    pub(super) connection_state: RwLock<ConnectionState>,
    pub(super) handshake_hash: RwLock<Option<[u8; 32]>>,
    pub(super) last_pong: RwLock<Instant>,
}

pub(super) struct RemoteHandle {
    pub(super) inner: Arc<RemoteInner>,
}

impl Drop for RemoteHandle {
    fn drop(&mut self) {
        self.inner.close("the host connection was closed");
    }
}

#[derive(Clone)]
pub struct RemoteHostClient {
    pub(super) handle: Arc<RemoteHandle>,
}

impl fmt::Debug for RemoteHostClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RemoteHostClient").finish_non_exhaustive()
    }
}

pub(super) fn read_lock<T>(lock: &RwLock<T>) -> std::sync::RwLockReadGuard<'_, T> {
    let Ok(guard) = lock.read() else {
        panic!("remote host client read lock poisoned");
    };
    guard
}

pub(super) fn write_lock<T>(lock: &RwLock<T>) -> std::sync::RwLockWriteGuard<'_, T> {
    let Ok(guard) = lock.write() else {
        panic!("remote host client write lock poisoned");
    };
    guard
}

impl RemoteInner {
    pub(super) fn receipt(
        &self,
        interaction_id: String,
        prompt_digest: [u8; 32],
        option_id: String,
        fields_digest: [u8; 32],
    ) -> Option<ApprovalReceipt> {
        let keypair = self.config.signing_keypair.as_deref()?;
        let host_id = self.config.pinned_host?;
        let handshake_hash = *read_lock(&self.handshake_hash).as_ref()?;
        let mut receipt = ApprovalReceipt {
            host_id,
            handshake_hash,
            interaction_id,
            prompt_digest,
            option_id,
            fields_digest,
            device_id: keypair.verifying_key().device_id(),
            signature: String::new(),
        };
        receipt.sign(keypair);
        Some(receipt)
    }

    pub(super) fn set_connection_state(&self, state: ConnectionState) {
        *write_lock(&self.connection_state) = state;
    }

    pub(super) fn clear_handshake_hash(&self) {
        *write_lock(&self.handshake_hash) = None;
    }

    pub(super) fn touch_pong(&self) {
        *write_lock(&self.last_pong) = Instant::now();
    }
}
