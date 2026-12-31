use std::collections::BTreeMap;
use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kg_domain::{
    ApprovalDetail, Grid, HostProjection, InteractionOption, Op, OpError, OpResult,
    PendingInteractionId, PreferenceOp, ProjectId, ThreadId,
};
use kg_protocol::{
    AnswerTarget, ApprovalReceipt, ClientFrame, CompactGrid, DeviceScope, PairingUri,
    SigningKeypair, approval_digests, detail_digest, setup_interaction_id, setup_option_id,
    setup_prompt,
};
use serde_json::Value;
use tokio::sync::{broadcast, mpsc, oneshot, watch};

use crate::{
    error::ClientError,
    events::{ClientInner, Command, EventStream},
    noise::{NoiseConfig, PairOutcome, StoredConfig},
    state::{ClientState, ConnectionState, connection_tag},
    transport,
};

const EVENT_CAPACITY: usize = 256;
const PAIR_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug)]
pub struct ReceiptScope<'a> {
    pub action: &'a str,
    pub thread_id: Option<&'a ThreadId>,
    pub detail: Option<&'a ApprovalDetail>,
}

#[derive(Clone)]
pub struct NoiseClient {
    inner: Arc<ClientInner>,
    commands: mpsc::UnboundedSender<Command>,
}

impl fmt::Debug for NoiseClient {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("NoiseClient")
            .field("connected", &self.is_connected())
            .finish_non_exhaustive()
    }
}

impl NoiseClient {
    /// Redeems a pairing URI at the first reachable endpoint.
    /// # Errors
    /// Returns an error when no endpoint accepts the pairing or the host refuses it.
    pub async fn pair(
        uri: &PairingUri,
        device: &SigningKeypair,
        label: &str,
    ) -> Result<PairOutcome, ClientError> {
        Self::pair_with_timeout(uri, device, label, PAIR_TIMEOUT).await
    }

    /// Redeems a pairing URI, trying every endpoint with a per-endpoint timeout.
    /// # Errors
    /// Returns an error when no endpoint accepts the pairing or the host refuses it.
    pub async fn pair_with_timeout(
        uri: &PairingUri,
        device: &SigningKeypair,
        label: &str,
        timeout: Duration,
    ) -> Result<PairOutcome, ClientError> {
        if uri.endpoints.is_empty() {
            return Err(ClientError::NoEndpoint);
        }
        let mut last = ClientError::NoEndpoint;
        for endpoint in &uri.endpoints {
            match crate::noise::pair_endpoint(uri, device, label, endpoint, timeout).await {
                Ok(outcome) => return Ok(outcome),
                Err(error @ ClientError::Host(_)) => return Err(error),
                Err(error) => last = error,
            }
        }
        Err(last)
    }

    /// Connects to a paired host over a pinned `Noise_IK` TCP session.
    /// # Errors
    /// Returns an error when the handshake, host identity check, or first snapshot fails.
    pub async fn connect_noise(config: NoiseConfig) -> Result<Self, ClientError> {
        let connect_timeout = config.connect_timeout;
        let (commands, incoming) = mpsc::unbounded_channel();
        let (events, _) = broadcast::channel(EVENT_CAPACITY);
        let (shutdown, _) = watch::channel(false);
        let inner = Arc::new(ClientInner {
            config: StoredConfig::from(config),
            next_id: AtomicU64::new(1),
            state: Mutex::new(ClientState::default()),
            events,
            shutdown,
            connected: AtomicBool::new(false),
            connection: std::sync::atomic::AtomicU8::new(connection_tag(
                ConnectionState::Disconnected,
            )),
            session: Mutex::new(None),
        });
        let (ready, ready_rx) = oneshot::channel();
        let _supervisor = tokio::spawn(transport::supervise(Arc::clone(&inner), incoming, ready));
        let ready = if let Ok(result) = tokio::time::timeout(connect_timeout, ready_rx).await {
            result.map_err(|_| ClientError::Closed)?
        } else {
            let _ = inner.shutdown.send_replace(true);
            return Err(ClientError::Timeout);
        };
        ready?;
        Ok(Self { inner, commands })
    }

    fn send_command(&self, command: Command) -> Result<(), ClientError> {
        self.commands.send(command).map_err(|_| ClientError::Closed)
    }

    #[must_use]
    pub fn snapshot(&self) -> Arc<HostProjection> {
        Arc::clone(&self.inner.lock_state().host)
    }

    #[must_use]
    pub fn state(&self) -> ClientState {
        self.inner.lock_state().clone()
    }

    #[must_use]
    pub fn preference(&self, key: &str) -> Option<Value> {
        self.inner.lock_state().prefs.get(key).cloned()
    }

    #[must_use]
    pub fn is_connected(&self) -> bool {
        self.inner.connected.load(Ordering::Acquire)
    }

    #[must_use]
    pub fn scope(&self) -> Option<DeviceScope> {
        self.inner
            .lock_session()
            .as_ref()
            .and_then(|session| session.scope)
    }

    #[must_use]
    pub fn connection_state(&self) -> ConnectionState {
        self.inner.connection_state()
    }

    #[must_use]
    pub fn terminal_compact(
        &self,
        thread_id: &ThreadId,
        terminal: Option<u32>,
    ) -> Option<CompactGrid> {
        self.inner
            .lock_state()
            .terminal_compact(thread_id, terminal)
            .cloned()
    }

    #[must_use]
    pub fn terminal_grid(&self, thread_id: &ThreadId, terminal: Option<u32>) -> Option<Grid> {
        self.inner.lock_state().terminal_grid(thread_id, terminal)
    }

    #[must_use]
    pub fn terminal_grid_arc(
        &self,
        thread_id: &ThreadId,
        terminal: Option<u32>,
    ) -> Option<Arc<Grid>> {
        self.inner
            .lock_state()
            .terminal_grid_arc(thread_id, terminal)
    }

    #[must_use]
    pub fn terminal_version(&self, thread_id: &ThreadId, terminal: Option<u32>) -> Option<u64> {
        self.inner
            .lock_state()
            .terminal_version(thread_id, terminal)
    }

    #[must_use]
    pub fn events(&self) -> EventStream {
        EventStream::new(self.inner.events.subscribe())
    }

    pub fn close(&self) {
        let _ = self.inner.shutdown.send_replace(true);
    }

    /// Drops the current connection and reconnects with the saved subscriptions.
    /// # Errors
    /// Returns an error when the client is already closed.
    pub fn reconnect(&self) -> Result<(), ClientError> {
        self.send_command(Command::Reconnect)
    }

    /// Drops the connection and stops reconnecting until [`Self::resume`].
    /// # Errors
    /// Returns an error when the client is already closed.
    pub fn suspend(&self) -> Result<(), ClientError> {
        self.send_command(Command::Suspend)
    }

    /// Reconnects after [`Self::suspend`].
    /// # Errors
    /// Returns an error when the client is already closed.
    pub fn resume(&self) -> Result<(), ClientError> {
        self.send_command(Command::Resume)
    }

    /// Stops a thread subscription and its replay cursor.
    /// # Errors
    /// Returns an error when the client is already closed.
    pub fn unsubscribe_thread(&self, thread_id: ThreadId) -> Result<(), ClientError> {
        self.send_command(Command::UnsubscribeThread { thread_id })
    }

    /// Stops a terminal subscription and drops its cached grid.
    /// # Errors
    /// Returns an error when the client is already closed.
    pub fn unsubscribe_terminal(
        &self,
        thread_id: ThreadId,
        terminal: Option<u32>,
    ) -> Result<(), ClientError> {
        self.send_command(Command::UnsubscribeTerminal {
            thread_id,
            terminal,
        })
    }

    /// Subscribes to a thread's event log, replaying events after `since_seq`.
    /// # Errors
    /// Returns an error when the client is already closed.
    pub fn subscribe_thread(
        &self,
        thread_id: ThreadId,
        since_seq: Option<u64>,
    ) -> Result<(), ClientError> {
        self.send_command(Command::SubscribeThread {
            thread_id,
            since_seq,
        })
    }

    /// Subscribes to a terminal screen and fetches its current grid.
    /// # Errors
    /// Returns an error when the connection closes or the grid request is refused.
    pub async fn subscribe_terminal(
        &self,
        thread_id: ThreadId,
        extra: Option<u32>,
    ) -> Result<(), ClientError> {
        self.send_command(Command::SubscribeTerminal {
            thread_id: thread_id.clone(),
            terminal: extra,
        })?;
        let (reply, replied) = oneshot::channel();
        self.send_command(Command::GridRequest {
            id: self.inner.next_id(),
            thread_id,
            terminal: extra,
            reply,
        })?;
        replied.await.map_err(|_| ClientError::Closed)??;
        Ok(())
    }

    /// Dispatches one operation and waits for its reply.
    /// # Errors
    /// Returns a typed host or transport error when the operation fails.
    pub async fn dispatch(&self, op: Op) -> Result<OpResult, ClientError> {
        let preference_key = match &op {
            Op::Preference(PreferenceOp::Get { key } | PreferenceOp::Set { key, .. })
                if kg_domain::prefs::scope(key) == kg_domain::PreferenceScope::Shared =>
            {
                Some(key.clone())
            }
            _ => None,
        };
        if let Op::Preference(PreferenceOp::Get { key }) = &op
            && kg_domain::prefs::scope(key) == kg_domain::PreferenceScope::Shared
            && let Some(value) = self.preference(key)
        {
            return Ok(OpResult::Setting(value));
        }
        let result = self
            .request_op(|id| ClientFrame::Dispatch {
                id,
                op: Box::new(op),
            })
            .await?;
        if let (Some(key), OpResult::Setting(value)) = (preference_key, &result) {
            self.inner.lock_state().prefs.set(key, value.clone());
        }
        Ok(result)
    }

    /// Signs an approval receipt for the current encrypted session.
    /// # Errors
    /// Returns an error when there is no live encrypted session.
    pub fn approval_receipt(
        &self,
        interaction_id: &str,
        prompt: &str,
        option_id: &str,
        fields: &BTreeMap<String, Value>,
        scope: ReceiptScope<'_>,
    ) -> Result<ApprovalReceipt, ClientError> {
        let auth = self.inner.lock_session().ok_or(ClientError::NotConnected)?;
        let device = SigningKeypair::from_seed(*self.inner.config.device_seed);
        let digests = approval_digests(prompt, fields);
        let mut receipt = ApprovalReceipt {
            host_id: auth.host_id,
            handshake_hash: auth.handshake_hash,
            interaction_id: interaction_id.to_owned(),
            action: scope.action.to_owned(),
            thread_id: scope
                .thread_id
                .map_or_else(String::new, |thread| thread.0.clone()),
            prompt_digest: digests.prompt_digest,
            option_id: option_id.to_owned(),
            fields_digest: digests.fields_digest,
            detail_digest: detail_digest(scope.detail),
            device_id: device.verifying_key().device_id(),
            signature: String::new(),
        };
        receipt.sign(&device);
        Ok(receipt)
    }

    /// Sends an answer with an explicit signed receipt.
    /// # Errors
    /// Returns a typed host or transport error when the answer is rejected.
    pub async fn answer_with_receipt(
        &self,
        target: AnswerTarget,
        option_id: &str,
        fields: BTreeMap<String, Value>,
        receipt: ApprovalReceipt,
    ) -> Result<OpResult, ClientError> {
        self.request_op(|id| ClientFrame::PersonAnswer {
            id,
            target,
            option_id: option_id.to_owned(),
            fields,
            receipt: Some(receipt),
        })
        .await
    }

    /// Answers a pending interaction, signing the receipt for `prompt`.
    /// # Errors
    /// Returns a typed host or transport error when the answer is rejected.
    pub async fn answer_with_prompt(
        &self,
        target: AnswerTarget,
        prompt: &str,
        option_id: &str,
        fields: BTreeMap<String, Value>,
    ) -> Result<OpResult, ClientError> {
        let (interaction_id, thread_id) = match &target {
            AnswerTarget::Thread {
                thread_id,
                interaction_id,
            } => (interaction_id.0.clone(), Some(thread_id)),
            AnswerTarget::Standalone { interaction_id } => (interaction_id.0.clone(), None),
        };
        let detail = self.pending_detail(thread_id, &interaction_id);
        let scope = ReceiptScope {
            action: "answer",
            thread_id,
            detail: detail.as_ref(),
        };
        let receipt = self.approval_receipt(&interaction_id, prompt, option_id, &fields, scope)?;
        self.answer_with_receipt(target, option_id, fields, receipt)
            .await
    }

    /// Answers a pending interaction found in the current snapshot.
    /// # Errors
    /// Returns a typed host or transport error when the interaction is missing or rejected.
    pub async fn answer(
        &self,
        target: AnswerTarget,
        option_id: &str,
        fields: BTreeMap<String, Value>,
    ) -> Result<OpResult, ClientError> {
        let prompt = {
            let state = self.inner.lock_state();
            match &target {
                AnswerTarget::Thread {
                    thread_id,
                    interaction_id,
                } => state
                    .host
                    .interaction_title(Some(thread_id), interaction_id),
                AnswerTarget::Standalone { interaction_id } => {
                    state.host.interaction_title(None, interaction_id)
                }
            }
            .map(str::to_owned)
        }
        .ok_or_else(|| ClientError::Host(OpError::NotFound("pending interaction".into())))?;
        self.answer_with_prompt(target, &prompt, option_id, fields)
            .await
    }

    /// Cancels a pending question on a thread.
    /// # Errors
    /// Returns a typed host or transport error when the question is missing or rejected.
    pub async fn cancel_question(
        &self,
        thread_id: ThreadId,
        interaction_id: PendingInteractionId,
    ) -> Result<OpResult, ClientError> {
        let prompt = {
            let state = self.inner.lock_state();
            state
                .host
                .interaction_title(Some(&thread_id), &interaction_id)
                .map(str::to_owned)
        }
        .ok_or_else(|| ClientError::Host(OpError::NotFound("pending interaction".into())))?;
        let fields = BTreeMap::new();
        let detail = self.pending_detail(Some(&thread_id), &interaction_id.0);
        let receipt = self.approval_receipt(
            &interaction_id.0,
            &prompt,
            InteractionOption::CANCEL,
            &fields,
            ReceiptScope {
                action: "cancel",
                thread_id: Some(&thread_id),
                detail: detail.as_ref(),
            },
        )?;
        self.request_op(|id| ClientFrame::CancelQuestion {
            id,
            thread_id,
            interaction_id,
            receipt: Some(receipt),
        })
        .await
    }

    /// Approves or declines a project's setup script.
    /// # Errors
    /// Returns a typed host or transport error when the setup decision is rejected.
    pub async fn approve_setup(
        &self,
        project_id: ProjectId,
        hash: &str,
        run: bool,
    ) -> Result<OpResult, ClientError> {
        let fields = BTreeMap::new();
        let interaction_id = setup_interaction_id(&project_id, hash);
        let option_id = setup_option_id(run);
        let prompt = setup_prompt(&project_id, hash);
        let receipt = self.approval_receipt(
            &interaction_id,
            &prompt,
            option_id,
            &fields,
            ReceiptScope {
                action: "setup",
                thread_id: None,
                detail: None,
            },
        )?;
        self.request_op(|id| ClientFrame::ApproveSetup {
            id,
            project_id,
            hash: hash.to_owned(),
            run,
            receipt: Some(receipt),
        })
        .await
    }

    fn pending_detail(
        &self,
        thread_id: Option<&ThreadId>,
        interaction_id: &str,
    ) -> Option<ApprovalDetail> {
        let state = self.inner.lock_state();
        state
            .host
            .pending_interactions
            .iter()
            .chain(state.host.standalone_approvals.iter())
            .chain(state.host.pending.iter())
            .find(|interaction| {
                interaction.id.0 == interaction_id
                    && match thread_id {
                        Some(thread) => &interaction.thread_id == thread,
                        None => interaction.thread_id.0.is_empty(),
                    }
            })
            .and_then(|interaction| interaction.detail.clone())
    }

    async fn request_op(
        &self,
        build: impl FnOnce(u64) -> ClientFrame,
    ) -> Result<OpResult, ClientError> {
        let id = self.inner.next_id();
        let frame = build(id);
        let (reply, replied) = oneshot::channel();
        self.send_command(Command::Request {
            id,
            frame: Box::new(frame),
            reply,
        })?;
        replied.await.map_err(|_| ClientError::Closed)?
    }
}
