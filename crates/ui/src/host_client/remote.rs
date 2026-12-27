use std::collections::{BTreeMap, HashMap};
use std::hash::{Hash as _, Hasher as _};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Instant;

use async_channel::{Receiver, Sender};
use gpui::{App, AppContext as _, Task};
use kg_core::{CoreEvent, CoreEventBus, CoreEventSubscription, WorkspaceEvent, WorkspaceSnapshot};
use kg_domain::{
    NotifyReason, Op, OpError, OpResult, PendingInteractionId, PreferenceOp, PreferenceScope,
    ProjectId, ThreadId, ThreadOp, prefs,
};
use kg_protocol::{
    AnswerTarget, ClientFrame, GridSnapshot, HostEvent, HostFrame, WorkspaceDelta, WorkspaceState,
};
use serde_json::Value;

mod connection;
mod records;
mod state;
pub(crate) mod types;

pub use types::{ConnectionState, RemoteConfig, RemoteHostClient, RemoteTarget};
use types::{GridRequest, RemoteHandle, RemoteInner, RemoteState, read_lock, write_lock};

#[cfg(test)]
pub(super) use connection::backoff_delay;

impl RemoteInner {
    fn new(target: RemoteTarget, config: RemoteConfig) -> Self {
        Self {
            state: RwLock::new(RemoteState::new()),
            bus: CoreEventBus::default(),
            next_id: AtomicU64::new(1),
            replies: RwLock::new(HashMap::new()),
            grids: RwLock::new(HashMap::new()),
            preferences: RwLock::new(HashMap::new()),
            connection: RwLock::new(None),
            target,
            config,
            closed: AtomicBool::new(false),
            reconnecting: AtomicBool::new(false),
            link: AtomicU64::new(1),
            reconnect_pending: AtomicBool::new(false),
            connection_state: RwLock::new(ConnectionState::Connecting),
            handshake_hash: RwLock::new(None),
            last_pong: RwLock::new(Instant::now()),
        }
    }

    pub(super) fn snapshot(&self) -> Arc<WorkspaceSnapshot> {
        Arc::clone(&read_lock(&self.state).snapshot)
    }

    fn send_frame(&self, frame: ClientFrame) -> Result<(), OpError> {
        let connection = read_lock(&self.connection);
        let Some(connection) = connection.as_ref() else {
            return Err(OpError::Failed("the host connection is closed".into()));
        };
        match connection.frames.try_send(frame) {
            Ok(()) => Ok(()),
            Err(async_channel::TrySendError::Full(_)) => {
                Err(OpError::Full("too many host requests are in flight".into()))
            }
            Err(async_channel::TrySendError::Closed(_)) => {
                Err(OpError::Failed("the host connection is closed".into()))
            }
        }
    }

    fn send_request<T: Send + 'static>(
        &self,
        pending: &RwLock<HashMap<u64, Sender<Result<T, OpError>>>>,
        frame: impl FnOnce(u64) -> ClientFrame,
    ) -> Result<Receiver<Result<T, OpError>>, OpError> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (sender, receiver) = async_channel::bounded(1);
        write_lock(pending).insert(id, sender);
        if let Err(error) = self.send_frame(frame(id)) {
            write_lock(pending).remove(&id);
            return Err(error);
        }
        Ok(receiver)
    }

    fn start_grid_request(
        &self,
        thread_id: &ThreadId,
        terminal: Option<u32>,
    ) -> Result<Receiver<Result<Option<GridSnapshot>, OpError>>, OpError> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (sender, receiver) = async_channel::bounded(1);
        write_lock(&self.grids).insert(
            id,
            GridRequest {
                sender,
                thread_id: thread_id.clone(),
                terminal,
            },
        );
        if let Err(error) = self.send_frame(ClientFrame::Grid {
            id,
            thread_id: thread_id.clone(),
            terminal,
        }) {
            write_lock(&self.grids).remove(&id);
            return Err(error);
        }
        Ok(receiver)
    }

    fn fetch_grid(&self, thread_id: &ThreadId, terminal: Option<u32>) {
        if read_lock(&self.grids)
            .values()
            .any(|request| request.thread_id == *thread_id && request.terminal == terminal)
        {
            return;
        }
        let _ = self.start_grid_request(thread_id, terminal);
    }

    fn local_preference(&self, key: &str) -> Value {
        read_lock(&self.preferences)
            .get(key)
            .cloned()
            .unwrap_or(Value::Null)
    }

    fn set_local_preference(&self, key: &str, value: Value) {
        write_lock(&self.preferences).insert(key.to_owned(), value);
    }

    fn prompt_digest(&self, id: &PendingInteractionId) -> [u8; 32] {
        let state = read_lock(&self.state);
        match state.pending.iter().find(|pending| &pending.id == id) {
            Some(pending) => digest_bytes(&serde_json::to_vec(pending).unwrap_or_default()),
            None => digest_bytes(id.0.as_bytes()),
        }
    }

    fn handle_frame(&self, frame: HostFrame) {
        match frame {
            HostFrame::Reply { id, result } => {
                if let Some(sender) = write_lock(&self.replies).remove(&id) {
                    let result: Result<Box<OpResult>, OpError> = result.into();
                    let _ = sender.try_send(result.map(|result| *result));
                }
            }
            HostFrame::Grid { id, grid } => {
                let request = write_lock(&self.grids).remove(&id);
                if let Some(request) = request {
                    if let Some(snapshot) = &grid {
                        self.apply_grid_snapshot(&request.thread_id, request.terminal, snapshot);
                    }
                    let _ = request.sender.try_send(Ok(grid));
                }
            }
            HostFrame::Snapshot {
                generation,
                projects,
                threads,
                environments,
                pending,
            } => self.apply_snapshot(generation, projects, threads, environments, Some(pending)),
            HostFrame::Event(event) => self.handle_event(event),
            HostFrame::Pong { .. } => self.touch_pong(),
            HostFrame::PairRedeemed { .. } | HostFrame::Waiting { .. } => {}
        }
    }

    fn handle_event(&self, event: HostEvent) {
        match event {
            HostEvent::WorkspaceChanged {
                generation,
                projects,
                threads,
                environments,
            } => self.apply_snapshot(generation, projects, threads, environments, None),
            HostEvent::ThreadEvent { thread_id, event } => {
                let project_id = read_lock(&self.state)
                    .thread_projects
                    .get(&thread_id)
                    .cloned();
                if let Some(project_id) = project_id {
                    let _ = self
                        .bus
                        .publish(CoreEvent::ThreadEvent { project_id, event });
                }
            }
            HostEvent::ScreenDirty {
                thread_id,
                terminal,
            } => {
                self.mark_grids_dirty(&thread_id, terminal);
                self.fetch_grid(&thread_id, terminal);
                let _ = self.bus.publish(CoreEvent::ScreenDirty {
                    thread_id,
                    extra: terminal,
                });
            }
            HostEvent::PendingChanged { pending } => self.apply_pending(pending),
            HostEvent::WorkspaceDelta(delta) => self.apply_workspace_delta(&delta),
            HostEvent::Notification(notification) => {
                let event = match notification.kind.as_str() {
                    "queue" => WorkspaceEvent::Queue(notification.thread_id),
                    "automation_paused" => {
                        WorkspaceEvent::AutomationPaused(notification.title, notification.body)
                    }
                    "asked" => WorkspaceEvent::Notice(notification.thread_id, NotifyReason::Asked),
                    "failed" => {
                        WorkspaceEvent::Notice(notification.thread_id, NotifyReason::Failed)
                    }
                    _ => WorkspaceEvent::Notice(notification.thread_id, NotifyReason::TurnEnded),
                };
                let _ = self.bus.publish(CoreEvent::Workspace(event));
            }
            HostEvent::PreferenceChanged(delta) => {
                self.set_local_preference(&delta.key, delta.value);
            }
            HostEvent::GridUpdate(_) | HostEvent::UiJob { .. } => {}
        }
    }
}

async fn wait_for<T>(receiver: Receiver<Result<T, OpError>>) -> Result<T, OpError> {
    match receiver.recv().await {
        Ok(result) => result,
        Err(_) => Err(OpError::Failed("the host connection is closed".into())),
    }
}

fn digest_bytes(bytes: &[u8]) -> [u8; 32] {
    let mut out = [0u8; 32];
    for (index, chunk) in out.chunks_mut(8).enumerate() {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        u64::try_from(index).unwrap_or_default().hash(&mut hasher);
        bytes.hash(&mut hasher);
        chunk.copy_from_slice(&hasher.finish().to_le_bytes());
    }
    out
}

impl RemoteHostClient {
    #[doc = "# Errors\n\nReturns an error when the target is not loopback, the connection fails, or the handshake fails."]
    pub fn connect(target: RemoteTarget) -> Result<Self, OpError> {
        Self::connect_with_config(target, RemoteConfig::default())
    }

    #[doc = "# Errors\n\nReturns an error when the target is not loopback, the connection fails, or the handshake fails."]
    pub fn connect_with_config(
        target: RemoteTarget,
        config: RemoteConfig,
    ) -> Result<Self, OpError> {
        let raw = connection::open(&target, &config).map_err(connection::OpenError::into_inner)?;
        let inner = Arc::new(RemoteInner::new(target, config));
        if let Err(error) = inner.install_connection(raw) {
            inner.close("could not start the host connection");
            return Err(error);
        }
        Ok(Self {
            handle: Arc::new(RemoteHandle { inner }),
        })
    }

    #[must_use]
    pub fn snapshot(&self) -> Arc<WorkspaceSnapshot> {
        self.handle.inner.snapshot()
    }

    #[must_use]
    pub fn subscribe_events(&self) -> CoreEventSubscription {
        self.handle.inner.bus.subscribe()
    }

    #[must_use]
    pub fn connection_state(&self) -> ConnectionState {
        *read_lock(&self.handle.inner.connection_state)
    }

    #[must_use]
    pub fn handshake_hash(&self) -> Option<[u8; 32]> {
        *read_lock(&self.handle.inner.handshake_hash)
    }

    #[must_use]
    pub fn host_generation(&self) -> u64 {
        read_lock(&self.handle.inner.state).host_generation
    }

    #[must_use]
    pub fn ui_revision(&self) -> u64 {
        read_lock(&self.handle.inner.state).ui_revision
    }

    pub fn dispatch(&self, op: Op, cx: &mut App) -> Task<Result<OpResult, OpError>> {
        if let Op::Preference(preference) = &op {
            match preference {
                PreferenceOp::Get { key } if prefs::scope(key) == PreferenceScope::DeviceLocal => {
                    let value = self.handle.inner.local_preference(key);
                    return Task::ready(Ok(OpResult::Setting(value)));
                }
                PreferenceOp::Set { key, value }
                    if prefs::scope(key) == PreferenceScope::DeviceLocal =>
                {
                    self.handle.inner.set_local_preference(key, value.clone());
                    return Task::ready(Ok(OpResult::Setting(value.clone())));
                }
                _ => {}
            }
        }
        let receiver: Receiver<Result<OpResult, OpError>> =
            match self
                .handle
                .inner
                .send_request(&self.handle.inner.replies, |id| ClientFrame::Dispatch {
                    id,
                    op: Box::new(op),
                }) {
                Ok(receiver) => receiver,
                Err(error) => return Task::ready(Err(error)),
            };
        cx.background_spawn(wait_for(receiver))
    }

    pub fn wake_shown(&self, id: &ThreadId, cx: &mut App) -> Task<Result<(), OpError>> {
        let task = self.dispatch(
            Op::Thread(ThreadOp::Wake {
                thread_id: id.clone(),
            }),
            cx,
        );
        cx.background_spawn(async move { task.await.map(|_| ()) })
    }

    #[must_use]
    pub fn themes_dir(&self) -> PathBuf {
        local_data_dir().join("themes")
    }

    pub fn answer(
        &self,
        thread_id: &ThreadId,
        interaction_id: PendingInteractionId,
        option_id: String,
        fields: BTreeMap<String, Value>,
        cx: &mut App,
    ) -> Task<Result<OpResult, OpError>> {
        self.person_answer(
            AnswerTarget::Thread {
                thread_id: thread_id.clone(),
                interaction_id,
            },
            option_id,
            fields,
            cx,
        )
    }

    pub fn answer_standalone(
        &self,
        interaction_id: PendingInteractionId,
        option_id: String,
        cx: &mut App,
    ) -> Task<Result<OpResult, OpError>> {
        let receiver = match self.send_person_answer(
            AnswerTarget::Standalone {
                interaction_id: interaction_id.clone(),
            },
            option_id,
            BTreeMap::new(),
        ) {
            Ok(receiver) => receiver,
            Err(error) => return Task::ready(Err(error)),
        };
        let inner = Arc::clone(&self.handle.inner);
        cx.background_spawn(async move {
            let result = wait_for(receiver).await;
            if result.is_ok() {
                inner.remove_approval(&interaction_id);
            }
            result
        })
    }

    fn send_person_answer(
        &self,
        target: AnswerTarget,
        option_id: String,
        fields: BTreeMap<String, Value>,
    ) -> Result<Receiver<Result<OpResult, OpError>>, OpError> {
        let interaction_id = match &target {
            AnswerTarget::Thread { interaction_id, .. }
            | AnswerTarget::Standalone { interaction_id } => interaction_id.clone(),
        };
        let prompt_digest = self.handle.inner.prompt_digest(&interaction_id);
        let fields_digest = digest_bytes(&serde_json::to_vec(&fields).unwrap_or_default());
        let receipt = self.handle.inner.receipt(
            interaction_id.to_string(),
            prompt_digest,
            option_id.clone(),
            fields_digest,
        );
        self.handle
            .inner
            .send_request(&self.handle.inner.replies, |id| ClientFrame::PersonAnswer {
                id,
                target,
                option_id,
                fields,
                receipt,
            })
    }

    fn person_answer(
        &self,
        target: AnswerTarget,
        option_id: String,
        fields: BTreeMap<String, Value>,
        cx: &mut App,
    ) -> Task<Result<OpResult, OpError>> {
        let receiver = match self.send_person_answer(target, option_id, fields) {
            Ok(receiver) => receiver,
            Err(error) => return Task::ready(Err(error)),
        };
        cx.background_spawn(wait_for(receiver))
    }

    pub fn cancel_question(
        &self,
        thread_id: &ThreadId,
        interaction_id: PendingInteractionId,
        cx: &mut App,
    ) -> Task<Result<OpResult, OpError>> {
        let receiver = match self
            .handle
            .inner
            .send_request(&self.handle.inner.replies, |id| {
                ClientFrame::CancelQuestion {
                    id,
                    thread_id: thread_id.clone(),
                    interaction_id,
                }
            }) {
            Ok(receiver) => receiver,
            Err(error) => return Task::ready(Err(error)),
        };
        cx.background_spawn(wait_for(receiver))
    }

    pub fn approve_setup(
        &self,
        project_id: ProjectId,
        hash: &str,
        run: bool,
        cx: &mut App,
    ) -> Task<Result<(), OpError>> {
        let interaction_id = hash.to_owned();
        let option_id = if run { "run" } else { "approve" }.to_owned();
        let prompt_digest = digest_bytes(format!("setup:{project_id}:{hash}:{run}").as_bytes());
        let fields_digest = digest_bytes(format!("{project_id}\0{hash}\0{run}").as_bytes());
        let receipt =
            self.handle
                .inner
                .receipt(interaction_id, prompt_digest, option_id, fields_digest);
        let receiver = match self
            .handle
            .inner
            .send_request(&self.handle.inner.replies, |id| ClientFrame::ApproveSetup {
                id,
                project_id,
                hash: hash.to_owned(),
                run,
                receipt,
            }) {
            Ok(receiver) => receiver,
            Err(error) => return Task::ready(Err(error)),
        };
        let task = cx.background_spawn(wait_for(receiver));
        cx.background_spawn(async move { task.await.map(|_| ()) })
    }

    pub fn grid_snapshot(
        &self,
        thread_id: &ThreadId,
        cx: &mut App,
    ) -> Task<Result<Option<GridSnapshot>, OpError>> {
        let receiver = match self.handle.inner.start_grid_request(thread_id, None) {
            Ok(receiver) => receiver,
            Err(error) => return Task::ready(Err(error)),
        };
        cx.background_spawn(wait_for(receiver))
    }

    pub fn apply_workspace_delta(&self, delta: &WorkspaceDelta) {
        self.handle.inner.apply_workspace_delta(delta);
    }

    pub fn apply_workspace_state(&self, state: &WorkspaceState) {
        self.handle.inner.apply_workspace_state(state);
    }
}

fn local_data_dir() -> PathBuf {
    if let Some(dir) = non_empty_var("KG_DATA_DIR") {
        return PathBuf::from(dir);
    }
    if let Some(home) = non_empty_var("HOME").or_else(|| non_empty_var("USERPROFILE")) {
        return PathBuf::from(home).join(".kagan");
    }
    std::env::temp_dir().join("kagan")
}

fn non_empty_var(name: &str) -> Option<std::ffi::OsString> {
    std::env::var_os(name).filter(|value| !value.is_empty())
}
