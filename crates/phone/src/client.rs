use std::collections::BTreeMap;
use std::sync::Arc;

use gpui::{App, AppContext as _, Task};
use kg_client::{AnswerTarget, ClientError, EventStream, NoiseClient, PairOutcome};
use kg_domain::{Grid, HostProjection, Op, OpError, OpResult, PendingInteractionId, ThreadId};
use kg_protocol::{DeviceScope, SigningKeypair};
use kg_ui_shared::client::UiClient;
use thiserror::Error;

use crate::pairing::{DeviceCredentials, PairingError, PairingRequest};

#[derive(Debug, Error)]
pub enum PhoneError {
    #[error("{0}")]
    Pairing(#[from] PairingError),
    #[error("{0}")]
    Client(#[from] ClientError),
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
    client: NoiseClient,
    credentials: DeviceCredentials,
}

const AWAITING_APPROVAL_REFUSAL: &str =
    "non-loopback sessions require noise ik with a paired device";
const AWAITING_APPROVAL_UI_ROLE_REFUSALS: [&str; 2] = [
    "the ui role requires a local ui nonce or a paired device key",
    "the ui role requires a paired device key",
];

/// Returns true while a paired device only has viewer scope and awaits desktop approval.
#[must_use]
pub fn scope_awaits_approval(scope: Option<DeviceScope>) -> bool {
    scope == Some(DeviceScope::Viewer)
}

/// Returns true when a connection refusal means the device paired but awaits desktop approval.
#[must_use]
pub fn is_awaiting_approval_error(error: &PhoneError) -> bool {
    matches!(
        error,
        PhoneError::Client(ClientError::Host(kg_domain::OpError::Invalid(message)))
            if message == AWAITING_APPROVAL_REFUSAL
                || AWAITING_APPROVAL_UI_ROLE_REFUSALS
                    .iter()
                    .any(|prefix| message.starts_with(prefix))
    )
}

/// Returns a plain-language message when a connection error means the host is unreachable.
#[must_use]
pub fn unreachable_host_message(error: &PhoneError) -> Option<&'static str> {
    matches!(
        error,
        PhoneError::Client(
            ClientError::Timeout
                | ClientError::Io(_)
                | ClientError::Disconnected
                | ClientError::NotConnected
        )
    )
    .then_some("Can't reach host — check Tailscale or Wi-Fi")
}

/// Returns a human-readable connection error message for UI surfaces.
#[must_use]
pub fn friendly_error(error: &PhoneError) -> String {
    unreachable_host_message(error).map_or_else(|| error.to_string(), str::to_owned)
}

impl RemoteSession {
    /// Redeems a pairing ticket for a fresh device key without losing the credentials when
    /// the host keeps the device pending desktop approval.
    ///
    /// # Errors
    /// Returns [`PhoneError`] if pairing fails.
    pub async fn pair(
        request: PairingRequest,
    ) -> Result<(PairOutcome, DeviceCredentials), PhoneError> {
        let device = SigningKeypair::generate();
        let uri = request.uri.clone();
        let label = request.label.clone();
        let (outcome, device) = kg_client::run(async move {
            NoiseClient::pair(&uri, &device, &label)
                .await
                .map(|outcome| (outcome, device))
        })
        .await??;
        let credentials = DeviceCredentials::from_pairing(
            &request.uri,
            &outcome,
            &device,
            request.label,
            request.host_alias,
        );
        Ok((outcome, credentials))
    }

    /// Connects to an already-paired host using persisted [`DeviceCredentials`].
    ///
    /// # Errors
    /// Returns [`PhoneError`] if the Noise handshake or initial snapshot fails.
    pub async fn connect(credentials: DeviceCredentials) -> Result<Self, PhoneError> {
        let config = credentials.noise_config(format!("kg-phone/{}", env!("CARGO_PKG_VERSION")));
        let client =
            kg_client::run(async move { NoiseClient::connect_noise(config).await }).await??;
        Ok(Self {
            client,
            credentials,
        })
    }

    #[must_use]
    pub fn credentials(&self) -> &DeviceCredentials {
        &self.credentials
    }

    #[must_use]
    pub fn scope(&self) -> Option<DeviceScope> {
        self.client.scope()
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
        let target = match thread_id {
            Some(thread_id) => AnswerTarget::Thread {
                thread_id,
                interaction_id,
            },
            None => AnswerTarget::Standalone { interaction_id },
        };
        cx.background_spawn(async move {
            match kg_client::run(
                async move { client.answer(target, &option_id, BTreeMap::new()).await },
            )
            .await
            {
                Ok(Ok(result)) => Ok(result),
                Ok(Err(ClientError::Host(error))) => Err(error),
                Ok(Err(other)) | Err(other) => Err(OpError::Failed(other.to_string())),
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
        cx.background_spawn(async move {
            match kg_client::run(async move { client.dispatch(op).await }).await {
                Ok(Ok(result)) => Ok(result),
                Ok(Err(ClientError::Host(error))) => Err(error),
                Ok(Err(other)) | Err(other) => Err(OpError::Failed(other.to_string())),
            }
        })
    }

    fn watch_thread(&self, thread_id: &ThreadId) {
        let _ = self.client.subscribe_thread(thread_id.clone(), None);
    }

    fn unwatch_thread(&self, thread_id: &ThreadId) {
        let _ = self.client.unsubscribe_thread(thread_id.clone());
    }

    fn watch_terminal(&self, thread_id: &ThreadId, terminal: Option<u32>, cx: &mut App) {
        let client = self.client.clone();
        let thread_id = thread_id.clone();
        cx.background_spawn(async move {
            let _ =
                kg_client::run(async move { client.subscribe_terminal(thread_id, terminal).await })
                    .await;
        })
        .detach();
    }

    fn unwatch_terminal(&self, thread_id: &ThreadId, terminal: Option<u32>) {
        let _ = self
            .client
            .unsubscribe_terminal(thread_id.clone(), terminal);
    }
}
