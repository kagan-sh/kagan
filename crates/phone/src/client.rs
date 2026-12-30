use std::collections::BTreeMap;
use std::sync::Arc;

use gpui::{App, AppContext as _, Task};
use kg_client::{AnswerTarget, ClientError, EventStream, NoiseClient};
use kg_domain::{Grid, HostProjection, Op, OpError, OpResult, PendingInteractionId, ThreadId};
use kg_protocol::SigningKeypair;
use kg_ui_shared::client::UiClient;
use thiserror::Error;

use crate::pairing::{DeviceCredentials, PairingError, PairingRequest};

#[derive(Debug, Error)]
pub enum PhoneError {
    #[error("{0}")]
    Pairing(#[from] PairingError),
    #[error("{0}")]
    Client(#[from] ClientError),
    #[error("background runtime unavailable: {0}")]
    Runtime(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ConnectionState {
    #[default]
    Disconnected,
    Connecting,
    Connected {
        host_id: String,
    },
    Reconnecting {
        reason: String,
    },
    Failed(String),
}

impl ConnectionState {
    #[must_use]
    pub fn is_connected(&self) -> bool {
        matches!(self, Self::Connected { .. })
    }

    #[must_use]
    pub fn banner(&self) -> Option<String> {
        match self {
            Self::Disconnected => Some("Not connected to a host".into()),
            Self::Connecting => Some("Connecting…".into()),
            Self::Connected { .. } => None,
            Self::Reconnecting { reason } => Some(format!("Reconnecting: {reason}")),
            Self::Failed(reason) => Some(format!("Connection failed: {reason}")),
        }
    }
}

#[derive(Clone, Debug)]
pub struct RemoteSession {
    runtime: Arc<tokio::runtime::Runtime>,
    client: NoiseClient,
    credentials: DeviceCredentials,
}

impl RemoteSession {
    fn new_runtime() -> Result<Arc<tokio::runtime::Runtime>, PhoneError> {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map(Arc::new)
            .map_err(|error| PhoneError::Runtime(error.to_string()))
    }

    /// Pairs a new device key with the host named in `request` and opens a `Noise_IK` session.
    ///
    /// # Errors
    /// Returns [`PhoneError`] if pairing or the initial connection fails.
    pub async fn pair_and_connect(request: PairingRequest) -> Result<Self, PhoneError> {
        let runtime = Self::new_runtime()?;
        let device = SigningKeypair::generate();
        let uri = request.uri.clone();
        let label = request.label.clone();
        let outcome = runtime
            .spawn(async move {
                NoiseClient::pair(&uri, &device, &label)
                    .await
                    .map(|o| (o, device))
            })
            .await
            .map_err(|error| PhoneError::Runtime(error.to_string()))??;
        let credentials = DeviceCredentials::from_pairing(&request.uri, &outcome.0, &outcome.1);
        Self::connect_with_runtime(runtime, credentials).await
    }

    /// Connects to an already-paired host using persisted [`DeviceCredentials`].
    ///
    /// # Errors
    /// Returns [`PhoneError`] if the Noise handshake or initial snapshot fails.
    pub async fn connect(credentials: DeviceCredentials) -> Result<Self, PhoneError> {
        let runtime = Self::new_runtime()?;
        Self::connect_with_runtime(runtime, credentials).await
    }

    async fn connect_with_runtime(
        runtime: Arc<tokio::runtime::Runtime>,
        credentials: DeviceCredentials,
    ) -> Result<Self, PhoneError> {
        let config = credentials.noise_config(format!("kg-phone/{}", env!("CARGO_PKG_VERSION")));
        let client = runtime
            .spawn(async move { NoiseClient::connect_noise(config).await })
            .await
            .map_err(|error| PhoneError::Runtime(error.to_string()))??;
        Ok(Self {
            runtime,
            client,
            credentials,
        })
    }

    #[must_use]
    pub fn credentials(&self) -> &DeviceCredentials {
        &self.credentials
    }

    #[must_use]
    pub fn events(&self) -> EventStream {
        self.client.events()
    }

    pub fn close(&self) {
        self.client.close();
    }

    /// Answers a pending thread or standalone approval with a signed receipt.
    pub fn answer(
        &self,
        thread_id: Option<ThreadId>,
        interaction_id: PendingInteractionId,
        option_id: String,
        cx: &mut App,
    ) -> Task<Result<OpResult, OpError>> {
        let client = self.client.clone();
        let runtime = Arc::clone(&self.runtime);
        let target = match thread_id {
            Some(thread_id) => AnswerTarget::Thread {
                thread_id,
                interaction_id,
            },
            None => AnswerTarget::Standalone { interaction_id },
        };
        cx.background_spawn(async move {
            let handle = runtime
                .spawn(async move { client.answer(target, &option_id, BTreeMap::new()).await });
            match handle.await {
                Ok(Ok(result)) => Ok(result),
                Ok(Err(ClientError::Host(error))) => Err(error),
                Ok(Err(other)) => Err(OpError::Failed(other.to_string())),
                Err(error) => Err(OpError::Failed(error.to_string())),
            }
        })
    }
}

impl UiClient for RemoteSession {
    fn snapshot(&self) -> Arc<HostProjection> {
        self.client.snapshot()
    }

    fn grid(&self, thread_id: &ThreadId, terminal: Option<u32>) -> Option<Arc<Grid>> {
        self.client.terminal_grid_arc(thread_id, terminal)
    }

    fn is_remote(&self) -> bool {
        true
    }

    fn dispatch(&self, op: Op, cx: &mut App) -> Task<Result<OpResult, OpError>> {
        let client = self.client.clone();
        let runtime = Arc::clone(&self.runtime);
        cx.background_spawn(async move {
            let handle = runtime.spawn(async move { client.dispatch(op).await });
            match handle.await {
                Ok(Ok(result)) => Ok(result),
                Ok(Err(ClientError::Host(error))) => Err(error),
                Ok(Err(other)) => Err(OpError::Failed(other.to_string())),
                Err(error) => Err(OpError::Failed(error.to_string())),
            }
        })
    }

    fn watch_thread(&self, thread_id: &ThreadId) {
        let _ = self.client.subscribe_thread(thread_id.clone(), None);
    }

    fn unwatch_thread(&self, thread_id: &ThreadId) {
        let _ = self.client.unsubscribe_thread(thread_id.clone());
    }

    fn watch_terminal(&self, thread_id: &ThreadId, terminal: Option<u32>, _cx: &mut App) {
        let client = self.client.clone();
        let thread_id = thread_id.clone();
        self.runtime.spawn(async move {
            let _ = client.subscribe_terminal(thread_id, terminal).await;
        });
    }

    fn unwatch_terminal(&self, thread_id: &ThreadId, terminal: Option<u32>) {
        let _ = self
            .client
            .unsubscribe_terminal(thread_id.clone(), terminal);
    }
}
