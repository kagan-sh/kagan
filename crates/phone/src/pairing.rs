use std::fmt;

use kg_client::{NoiseConfig, PairOutcome};
use kg_protocol::{CryptoError, PairingUri, SigningKeypair, VerifyingPubkey};
use thiserror::Error;
use zeroize::Zeroizing;

#[derive(Debug, Error)]
pub enum PairingError {
    #[error("pairing URI is empty")]
    EmptyUri,
    #[error("invalid pairing URI: {0}")]
    InvalidUri(#[from] CryptoError),
    #[error("pairing URI has no reachable endpoints")]
    NoEndpoints,
    #[error("device label cannot be empty")]
    EmptyLabel,
}

#[derive(Clone, PartialEq, Eq)]
pub struct DeviceCredentials {
    pub endpoint: String,
    pub host_id: String,
    pub host_pubkey: [u8; 32],
    pub device_id: String,
    device_seed: Zeroizing<[u8; 32]>,
}

impl fmt::Debug for DeviceCredentials {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DeviceCredentials")
            .field("endpoint", &self.endpoint)
            .field("host_id", &self.host_id)
            .field("device_id", &self.device_id)
            .field("device_seed", &"<redacted>")
            .finish_non_exhaustive()
    }
}

impl DeviceCredentials {
    #[must_use]
    pub fn from_pairing(uri: &PairingUri, outcome: &PairOutcome, device: &SigningKeypair) -> Self {
        Self {
            endpoint: outcome.endpoint.clone(),
            host_id: outcome.host_id.clone(),
            host_pubkey: *uri.host_id.as_pubkey_bytes(),
            device_id: outcome.device_id.clone(),
            device_seed: Zeroizing::new(*device.seed()),
        }
    }

    #[must_use]
    pub fn short_device_id(&self) -> String {
        short_device_id(&self.device_id)
    }

    #[must_use]
    pub fn noise_config(&self, client_name: impl Into<String>) -> NoiseConfig {
        let device = SigningKeypair::from_seed(*self.device_seed);
        let host_key = VerifyingPubkey::from_bytes(self.host_pubkey);
        let mut config = NoiseConfig::new(self.endpoint.clone(), device, host_key);
        config.client_name = client_name.into();
        config
    }
}

#[must_use]
pub fn short_device_id(device_id: &str) -> String {
    const PREFIX: &str = "kgd1_";
    match device_id.strip_prefix(PREFIX) {
        Some(rest) if rest.chars().count() > 8 => {
            let head: String = rest.chars().take(8).collect();
            format!("{PREFIX}{head}…")
        }
        _ => device_id.to_owned(),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PairingRequest {
    pub uri: PairingUri,
    pub label: String,
}

impl PairingRequest {
    /// Parses a pairing URI and validates the device label before redeeming.
    ///
    /// # Errors
    /// Returns [`PairingError`] when the URI is empty, malformed, lacks endpoints,
    /// or the device label is blank.
    pub fn parse(raw_uri: &str, raw_label: &str) -> Result<Self, PairingError> {
        let trimmed = raw_uri.trim();
        if trimmed.is_empty() {
            return Err(PairingError::EmptyUri);
        }
        let uri = PairingUri::parse(trimmed)?;
        if uri.endpoints.is_empty() {
            return Err(PairingError::NoEndpoints);
        }
        let label = raw_label.trim();
        if label.is_empty() {
            return Err(PairingError::EmptyLabel);
        }
        Ok(Self {
            uri,
            label: label.to_owned(),
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum PairingStatus {
    #[default]
    Idle,
    Redeeming,
    Paired(PairOutcome),
    AwaitingApproval {
        device_id: String,
        host_id: String,
    },
    Failed(String),
}

impl PairingStatus {
    #[must_use]
    pub fn awaiting_approval(credentials: &DeviceCredentials) -> Self {
        Self::AwaitingApproval {
            device_id: credentials.device_id.clone(),
            host_id: credentials.host_id.clone(),
        }
    }

    #[must_use]
    pub fn is_awaiting_approval(&self) -> bool {
        matches!(self, Self::AwaitingApproval { .. })
    }

    pub fn cancel(&mut self) {
        *self = Self::Idle;
    }
}
