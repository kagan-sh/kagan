use std::fmt;
use std::time::Duration;

use kg_client::{NoiseConfig, PairOutcome};
use kg_domain::base64;
use kg_protocol::{CryptoError, PairingUri, SigningKeypair, VerifyingPubkey};
use thiserror::Error;
use zeroize::Zeroizing;

pub const KEYCHAIN_URL: &str = "https://kagan.phone/device-credentials";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PairingField {
    Uri,
    Label,
}

#[derive(Debug, Error)]
pub enum PairingError {
    #[error("Paste a pairing link from Kagan Desktop or kg host pair.")]
    EmptyUri,
    #[error("That doesn't look like a valid kagan://pair link.")]
    InvalidUri(#[from] CryptoError),
    #[error("This pairing link has no host address.")]
    NoEndpoints,
    #[error("Enter a name for this device (for example, iPhone).")]
    EmptyLabel,
}

impl PairingError {
    #[must_use]
    pub const fn field(&self) -> PairingField {
        match self {
            Self::EmptyUri | Self::InvalidUri(_) | Self::NoEndpoints => PairingField::Uri,
            Self::EmptyLabel => PairingField::Label,
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct DeviceCredentials {
    pub endpoint: String,
    pub host_id: String,
    pub host_alias: Option<String>,
    pub device_label: String,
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
            .field("host_alias", &self.host_alias)
            .field("device_label", &self.device_label)
            .field("device_id", &self.device_id)
            .field("device_seed", &"<redacted>")
            .finish_non_exhaustive()
    }
}

impl DeviceCredentials {
    #[must_use]
    pub fn from_pairing(
        uri: &PairingUri,
        outcome: &PairOutcome,
        device: &SigningKeypair,
        device_label: impl Into<String>,
        host_alias: Option<String>,
    ) -> Self {
        let alias = host_alias
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty());
        let label = device_label.into();
        let device_label = if label.trim().is_empty() {
            "iPhone".to_owned()
        } else {
            label.trim().to_owned()
        };
        Self {
            endpoint: outcome.endpoint.clone(),
            host_id: outcome.host_id.clone(),
            host_alias: alias,
            device_label,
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
    pub fn verification_code(&self) -> String {
        verification_code(&self.device_id)
    }

    #[must_use]
    pub fn host_display_name(&self) -> String {
        self.host_alias
            .clone()
            .filter(|alias| !alias.is_empty())
            .unwrap_or_else(|| short_host_id(&self.host_id))
    }

    #[must_use]
    pub fn has_custom_alias(&self) -> bool {
        self.host_alias
            .as_deref()
            .is_some_and(|alias| !alias.trim().is_empty())
    }

    #[must_use]
    pub fn noise_config(&self, client_name: impl Into<String>) -> NoiseConfig {
        let device = SigningKeypair::from_seed(*self.device_seed);
        let host_key = VerifyingPubkey::from_bytes(self.host_pubkey);
        let mut config = NoiseConfig::new(self.endpoint.clone(), device, host_key);
        config.client_name = client_name.into();
        config
    }

    /// Serializes device credentials to JSON bytes for Keychain storage.
    ///
    /// # Errors
    /// Returns [`serde_json::Error`] if serialization fails.
    pub fn to_keychain_bytes(&self) -> Result<Vec<u8>, serde_json::Error> {
        serde_json::to_vec(&serde_json::json!({
            "endpoint": self.endpoint,
            "host_id": self.host_id,
            "host_alias": self.host_alias,
            "device_label": self.device_label,
            "host_pubkey": base64::encode(&self.host_pubkey),
            "device_id": self.device_id,
            "device_seed": base64::encode(&*self.device_seed),
        }))
    }

    /// Deserializes device credentials from Keychain JSON bytes.
    #[must_use]
    pub fn from_keychain_bytes(bytes: &[u8]) -> Option<Self> {
        let value: serde_json::Value = serde_json::from_slice(bytes).ok()?;
        let endpoint = value.get("endpoint")?.as_str()?.to_owned();
        let host_id = value.get("host_id")?.as_str()?.to_owned();
        let host_alias = value
            .get("host_alias")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned)
            .filter(|alias| !alias.trim().is_empty());
        let device_label = value.get("device_label")?.as_str()?.to_owned();
        let device_id = value.get("device_id")?.as_str()?.to_owned();
        let host_pubkey = decode_key32(value.get("host_pubkey")?.as_str()?)?;
        let device_seed = Zeroizing::new(decode_key32(value.get("device_seed")?.as_str()?)?);
        if endpoint.trim().is_empty() || host_id.trim().is_empty() || device_id.trim().is_empty() {
            return None;
        }
        Some(Self {
            endpoint,
            host_id,
            host_alias,
            device_label,
            host_pubkey,
            device_id,
            device_seed,
        })
    }
}

fn decode_key32(encoded: &str) -> Option<[u8; 32]> {
    let raw = base64::decode(encoded).ok()?;
    raw.try_into().ok()
}

#[must_use]
pub fn short_device_id(device_id: &str) -> String {
    short_prefixed_id(device_id, "kgd1_")
}

#[must_use]
pub fn short_host_id(host_id: &str) -> String {
    short_prefixed_id(host_id, "kg1_")
}

fn short_prefixed_id(raw: &str, prefix: &str) -> String {
    match raw.strip_prefix(prefix) {
        Some(rest) if rest.chars().count() > 8 => {
            let head: String = rest.chars().take(8).collect();
            format!("{prefix}{head}…")
        }
        _ => raw.to_owned(),
    }
}

#[must_use]
pub fn verification_code(device_id: &str) -> String {
    let body = device_id.strip_prefix("kgd1_").unwrap_or(device_id);
    let chars: Vec<char> = body
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(8)
        .map(|ch| ch.to_ascii_uppercase())
        .collect();
    if chars.len() <= 4 {
        return chars.into_iter().collect();
    }
    let left: String = chars[..4].iter().collect();
    let right: String = chars[4..].iter().collect();
    format!("{left} · {right}")
}

#[must_use]
pub const fn approval_poll_delay(attempt: u32) -> Duration {
    let secs = match attempt {
        0 => 2,
        1 => 4,
        2 => 8,
        _ => 15,
    };
    Duration::from_secs(secs)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PairingRequest {
    pub uri: PairingUri,
    pub label: String,
    pub host_alias: Option<String>,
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
            host_alias: None,
        })
    }

    #[must_use]
    pub fn with_alias(mut self, raw_alias: &str) -> Self {
        let trimmed = raw_alias.trim();
        self.host_alias = (!trimmed.is_empty()).then(|| trimmed.to_owned());
        self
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
        device_name: String,
        host_name: String,
        unreachable: Option<String>,
    },
    Failed(String),
}

impl PairingStatus {
    #[must_use]
    pub fn awaiting_approval(credentials: &DeviceCredentials) -> Self {
        Self::AwaitingApproval {
            device_id: credentials.device_id.clone(),
            host_id: credentials.host_id.clone(),
            device_name: credentials.device_label.clone(),
            host_name: credentials.host_display_name(),
            unreachable: None,
        }
    }

    #[must_use]
    pub fn is_awaiting_approval(&self) -> bool {
        matches!(self, Self::AwaitingApproval { .. })
    }

    pub fn set_unreachable(&mut self, message: Option<String>) {
        if let Self::AwaitingApproval { unreachable, .. } = self {
            *unreachable = message;
        }
    }

    pub fn cancel(&mut self) {
        *self = Self::Idle;
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadyPair {
    pub host_id: String,
    pub endpoint: String,
    pub replacing_active: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PairingLinkOutcome {
    Ready {
        uri: String,
        host_id: String,
        endpoint: String,
    },
    Invalid {
        uri: String,
        error: String,
    },
}

#[must_use]
pub fn extract_pairing_url(urls: &[String]) -> Option<&str> {
    urls.iter().find_map(|raw| {
        let trimmed = raw.trim();
        let prefix = trimmed.get(..6)?;
        prefix.eq_ignore_ascii_case("kagan:").then_some(trimmed)
    })
}

#[must_use]
pub fn evaluate_pairing_link(raw: &str) -> PairingLinkOutcome {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return PairingLinkOutcome::Invalid {
            uri: String::new(),
            error: PairingError::EmptyUri.to_string(),
        };
    }
    match PairingUri::parse(trimmed) {
        Ok(parsed) if !parsed.endpoints.is_empty() => PairingLinkOutcome::Ready {
            uri: trimmed.to_owned(),
            host_id: parsed.host_id.to_string(),
            endpoint: parsed.endpoints[0].clone(),
        },
        Ok(_) => PairingLinkOutcome::Invalid {
            uri: trimmed.to_owned(),
            error: PairingError::NoEndpoints.to_string(),
        },
        Err(error) => PairingLinkOutcome::Invalid {
            uri: trimmed.to_owned(),
            error: PairingError::InvalidUri(error).to_string(),
        },
    }
}

/// Reads plain text or a URL string directly from `UIPasteboard` on iOS when GPUI's clipboard returns empty.
#[must_use]
pub fn read_ios_clipboard_text() -> Option<String> {
    #[cfg(target_os = "ios")]
    {
        use objc2::rc::Retained;
        use objc2::runtime::AnyObject;
        use objc2::{class, msg_send};
        use objc2_foundation::NSString;

        // SAFETY: UIPasteboard.generalPasteboard, string, URL, and absoluteString are standard UIKit/Foundation selectors called on the main thread.
        unsafe {
            let pasteboard: Option<Retained<AnyObject>> =
                msg_send![class!(UIPasteboard), generalPasteboard];
            let pasteboard = pasteboard?;
            let string: Option<Retained<NSString>> = msg_send![&pasteboard, string];
            if let Some(text) = string {
                let value = text.to_string();
                if !value.trim().is_empty() {
                    return Some(value);
                }
            }
            let url: Option<Retained<AnyObject>> = msg_send![&pasteboard, URL];
            if let Some(url) = url {
                let abs: Option<Retained<NSString>> = msg_send![&url, absoluteString];
                if let Some(text) = abs {
                    let value = text.to_string();
                    if !value.trim().is_empty() {
                        return Some(value);
                    }
                }
            }
            None
        }
    }
    #[cfg(not(target_os = "ios"))]
    {
        None
    }
}

/// Checks whether the iOS pasteboard contains text or a URL without triggering a paste prompt.
#[must_use]
pub fn ios_clipboard_has_content() -> bool {
    #[cfg(target_os = "ios")]
    {
        use objc2::rc::Retained;
        use objc2::runtime::AnyObject;
        use objc2::{class, msg_send};

        // SAFETY: UIPasteboard.generalPasteboard, hasStrings, and hasURLs are standard UIKit queries called on the main thread.
        unsafe {
            let pasteboard: Option<Retained<AnyObject>> =
                msg_send![class!(UIPasteboard), generalPasteboard];
            let Some(pasteboard) = pasteboard else {
                return false;
            };
            let has_strings: bool = msg_send![&pasteboard, hasStrings];
            let has_urls: bool = msg_send![&pasteboard, hasURLs];
            has_strings || has_urls
        }
    }
    #[cfg(not(target_os = "ios"))]
    {
        false
    }
}
