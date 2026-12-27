use std::fmt;
use std::str::FromStr;

use ed25519_dalek::{Signature, Signer as _, SigningKey, VerifyingKey};
use rand_core::OsRng;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use sha2::{Digest as _, Sha256};

const BASE32_ALPHABET: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Domain {
    HostId,
    NoiseIk,
    NoiseXx,
    PairRedeem,
    Sas,
    RelayBind,
    Approve,
    TrustStore,
}

impl Domain {
    #[must_use]
    pub const fn prefix(self) -> &'static [u8] {
        match self {
            Self::HostId => b"kagan.v1.host_id\0",
            Self::NoiseIk => b"kagan.v1.noise_ik\0",
            Self::NoiseXx => b"kagan.v1.noise_xx\0",
            Self::PairRedeem => b"kagan.v1.pair_redeem\0",
            Self::Sas => b"kagan.v1.sas\0",
            Self::RelayBind => b"kagan.v1.relay_bind\0",
            Self::Approve => b"kagan.v1.approve\0",
            Self::TrustStore => b"kagan.v1.trust_store\0",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceScope {
    Viewer,
    Operator,
    Owner,
}

impl Serialize for DeviceScope {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(match self {
            Self::Viewer => "viewer",
            Self::Operator => "operator",
            Self::Owner => "owner",
        })
    }
}

impl<'de> Deserialize<'de> for DeviceScope {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match String::deserialize(deserializer)?.as_str() {
            "viewer" => Ok(Self::Viewer),
            "operator" => Ok(Self::Operator),
            "owner" => Ok(Self::Owner),
            _ => Err(serde::de::Error::custom("invalid device scope")),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum CryptoError {
    #[error("invalid base32 encoding")]
    InvalidBase32,
    #[error("invalid host id")]
    InvalidHostId,
    #[error("invalid device id")]
    InvalidDeviceId,
    #[error("id checksum mismatch")]
    ChecksumMismatch,
    #[error("invalid public key")]
    InvalidPublicKey,
    #[error("invalid signature")]
    InvalidSignature,
    #[error("invalid signature encoding")]
    InvalidSignatureEncoding,
    #[error("receipt host mismatch")]
    HostMismatch,
    #[error("receipt handshake mismatch")]
    HandshakeMismatch,
    #[error("receipt device mismatch")]
    DeviceMismatch,
    #[error("invalid pairing uri")]
    InvalidPairingUri,
    #[error("invalid hex")]
    InvalidHex,
}

fn sha256(parts: &[&[u8]]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update(part);
    }
    let digest = hasher.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

fn host_checksum(pubkey: &[u8; 32]) -> [u8; 4] {
    let digest = sha256(&[Domain::HostId.prefix(), pubkey]);
    [digest[0], digest[1], digest[2], digest[3]]
}

fn base32_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().saturating_mul(8).div_ceil(5));
    let mut buffer: u32 = 0;
    let mut bits: u32 = 0;
    for &byte in data {
        buffer = ((buffer << 8) | u32::from(byte)) & 0x1fff;
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            let index = usize::try_from((buffer >> bits) & 0x1f).unwrap_or(0);
            out.push(char::from(BASE32_ALPHABET[index]));
        }
    }
    if bits > 0 {
        let index = usize::try_from((buffer << (5 - bits)) & 0x1f).unwrap_or(0);
        out.push(char::from(BASE32_ALPHABET[index]));
    }
    out
}

fn base32_decode(text: &str) -> Result<Vec<u8>, CryptoError> {
    let mut out = Vec::new();
    let mut buffer: u32 = 0;
    let mut bits: u32 = 0;
    for byte in text.bytes() {
        let value = match byte {
            b'a'..=b'z' => byte - b'a',
            b'2'..=b'7' => byte - b'2' + 26,
            _ => return Err(CryptoError::InvalidBase32),
        };
        buffer = (buffer << 5) | u32::from(value);
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push(
                u8::try_from((buffer >> bits) & 0xff).map_err(|_| CryptoError::InvalidBase32)?,
            );
        }
    }
    if bits >= 5 {
        return Err(CryptoError::InvalidBase32);
    }
    if bits > 0 && buffer & ((1 << bits) - 1) != 0 {
        return Err(CryptoError::InvalidBase32);
    }
    Ok(out)
}

macro_rules! define_id {
    ($name:ident, $prefix:literal, $invalid:ident) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name([u8; 32]);

        impl $name {
            #[must_use]
            pub fn as_pubkey_bytes(&self) -> &[u8; 32] {
                &self.0
            }

            #[must_use]
            pub fn from_pubkey_bytes(bytes: [u8; 32]) -> Self {
                Self(bytes)
            }

            fn render(&self) -> String {
                let mut payload = [0u8; 36];
                payload[..32].copy_from_slice(&self.0);
                payload[32..].copy_from_slice(&host_checksum(&self.0));
                format!("{}{}", $prefix, base32_encode(&payload))
            }

            fn parse(text: &str) -> Result<Self, CryptoError> {
                let encoded = text.strip_prefix($prefix).ok_or(CryptoError::$invalid)?;
                let payload = base32_decode(encoded)?;
                let bytes: [u8; 36] = payload.try_into().map_err(|_| CryptoError::$invalid)?;
                let mut pubkey = [0u8; 32];
                pubkey.copy_from_slice(&bytes[..32]);
                if bytes[32..] != host_checksum(&pubkey)[..] {
                    return Err(CryptoError::ChecksumMismatch);
                }
                Ok(Self(pubkey))
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.render())
            }
        }

        impl FromStr for $name {
            type Err = CryptoError;

            fn from_str(text: &str) -> Result<Self, Self::Err> {
                Self::parse(text)
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(&self.render())
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let text = String::deserialize(deserializer)?;
                Self::parse(&text).map_err(serde::de::Error::custom)
            }
        }
    };
}

define_id!(HostId, "kg1_", InvalidHostId);
define_id!(DeviceId, "kgd1_", InvalidDeviceId);

fn domain_payload(domain: Domain, message: &[u8]) -> Vec<u8> {
    let prefix = domain.prefix();
    let mut payload = Vec::with_capacity(prefix.len().saturating_add(message.len()));
    payload.extend_from_slice(prefix);
    payload.extend_from_slice(message);
    payload
}

pub struct SigningKeypair {
    seed: [u8; 32],
    signing: SigningKey,
}

impl SigningKeypair {
    #[must_use]
    pub fn generate() -> Self {
        Self::from_signing(SigningKey::generate(&mut OsRng))
    }

    #[must_use]
    pub fn from_seed(seed: [u8; 32]) -> Self {
        let signing = SigningKey::from_bytes(&seed);
        Self { seed, signing }
    }

    fn from_signing(signing: SigningKey) -> Self {
        let seed = signing.to_bytes();
        Self { seed, signing }
    }

    #[must_use]
    pub fn seed(&self) -> &[u8; 32] {
        &self.seed
    }

    #[must_use]
    pub fn verifying_key(&self) -> VerifyingPubkey {
        VerifyingPubkey::from_bytes(self.signing.verifying_key().to_bytes())
    }

    #[must_use]
    pub fn sign(&self, domain: Domain, message: &[u8]) -> [u8; 64] {
        let payload = domain_payload(domain, message);
        self.signing.sign(&payload).to_bytes()
    }

    #[must_use]
    pub fn x25519_private_bytes(&self) -> [u8; 32] {
        self.signing.to_scalar_bytes()
    }
}

impl fmt::Debug for SigningKeypair {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SigningKeypair")
            .field("verifying_key", &self.verifying_key())
            .field("seed", &"<redacted>")
            .finish()
    }
}

impl Drop for SigningKeypair {
    fn drop(&mut self) {
        for byte in &mut self.seed {
            // SAFETY: write_volatile zeroizes the secret seed and cannot be elided.
            unsafe { std::ptr::write_volatile(byte, 0) };
        }
        std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VerifyingPubkey([u8; 32]);

impl VerifyingPubkey {
    #[must_use]
    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    #[must_use]
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    #[must_use]
    pub fn host_id(&self) -> HostId {
        HostId::from_pubkey_bytes(self.0)
    }

    #[must_use]
    pub fn device_id(&self) -> DeviceId {
        DeviceId::from_pubkey_bytes(self.0)
    }

    /// # Errors
    /// Returns [`CryptoError::InvalidPublicKey`] for a malformed Ed25519 key.
    pub fn x25519_public_bytes(&self) -> Result<[u8; 32], CryptoError> {
        VerifyingKey::from_bytes(&self.0)
            .map(|key| key.to_montgomery().to_bytes())
            .map_err(|_| CryptoError::InvalidPublicKey)
    }

    /// # Errors
    /// Returns [`CryptoError::InvalidPublicKey`] for a malformed key and
    /// [`CryptoError::InvalidSignature`] when the signature does not verify.
    pub fn verify_strict(
        &self,
        domain: Domain,
        message: &[u8],
        signature: &[u8; 64],
    ) -> Result<(), CryptoError> {
        let key = VerifyingKey::from_bytes(&self.0).map_err(|_| CryptoError::InvalidPublicKey)?;
        let signature = Signature::from_bytes(signature);
        let payload = domain_payload(domain, message);
        key.verify_strict(&payload, &signature)
            .map_err(|_| CryptoError::InvalidSignature)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalReceipt {
    pub host_id: HostId,
    pub handshake_hash: [u8; 32],
    pub interaction_id: String,
    pub prompt_digest: [u8; 32],
    pub option_id: String,
    pub fields_digest: [u8; 32],
    pub device_id: DeviceId,
    pub signature: String,
}

impl ApprovalReceipt {
    pub fn sign(&mut self, keypair: &SigningKeypair) {
        self.device_id = keypair.verifying_key().device_id();
        let payload = self.payload();
        self.signature = kg_domain::hex::encode(&keypair.sign(Domain::Approve, &payload));
    }

    /// # Errors
    /// Returns a mismatch error for a wrong host, handshake, or device, or an invalid signature
    /// when the signed payload does not verify.
    pub fn verify(
        &self,
        key: &VerifyingPubkey,
        host_id: &HostId,
        handshake_hash: &[u8; 32],
    ) -> Result<(), CryptoError> {
        if self.host_id != *host_id {
            return Err(CryptoError::HostMismatch);
        }
        if self.handshake_hash != *handshake_hash {
            return Err(CryptoError::HandshakeMismatch);
        }
        if self.device_id != key.device_id() {
            return Err(CryptoError::DeviceMismatch);
        }
        let bytes = kg_domain::hex::decode(&self.signature)
            .map_err(|_| CryptoError::InvalidSignatureEncoding)?;
        let signature: [u8; 64] = bytes
            .try_into()
            .map_err(|_| CryptoError::InvalidSignatureEncoding)?;
        key.verify_strict(Domain::Approve, &self.payload(), &signature)
    }

    fn payload(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(self.host_id.as_pubkey_bytes());
        out.extend_from_slice(&self.handshake_hash);
        push_text(&mut out, &self.interaction_id);
        out.extend_from_slice(&self.prompt_digest);
        push_text(&mut out, &self.option_id);
        out.extend_from_slice(&self.fields_digest);
        out.extend_from_slice(self.device_id.as_pubkey_bytes());
        out
    }
}

fn push_text(out: &mut Vec<u8>, text: &str) {
    let len = u64::try_from(text.len()).unwrap_or(u64::MAX);
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(text.as_bytes());
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairingUri {
    pub host_id: HostId,
    pub ticket: String,
    pub endpoints: Vec<String>,
}

impl PairingUri {
    #[must_use]
    pub fn encode(&self) -> String {
        format!(
            "kagan://pair?h={}&t={}&e={}",
            self.host_id,
            self.ticket,
            self.endpoints.join(",")
        )
    }

    /// # Errors
    /// Returns an error when the scheme, query fields, host id, or hex ticket is invalid.
    pub fn parse(text: &str) -> Result<Self, CryptoError> {
        let query = text
            .strip_prefix("kagan://pair?")
            .ok_or(CryptoError::InvalidPairingUri)?;
        let mut host_id = None;
        let mut ticket = None;
        let mut endpoints = None;
        for part in query.split('&') {
            let (key, value) = part.split_once('=').ok_or(CryptoError::InvalidPairingUri)?;
            match key {
                "h" if host_id.is_none() => host_id = Some(value.parse::<HostId>()?),
                "t" if ticket.is_none() => {
                    if value.is_empty() {
                        return Err(CryptoError::InvalidHex);
                    }
                    kg_domain::hex::decode(value).map_err(|_| CryptoError::InvalidHex)?;
                    ticket = Some(value.to_owned());
                }
                "e" if endpoints.is_none() => {
                    endpoints = Some(
                        value
                            .split(',')
                            .filter(|item| !item.is_empty())
                            .map(str::to_owned)
                            .collect(),
                    );
                }
                _ => return Err(CryptoError::InvalidPairingUri),
            }
        }
        Ok(Self {
            host_id: host_id.ok_or(CryptoError::InvalidPairingUri)?,
            ticket: ticket.ok_or(CryptoError::InvalidPairingUri)?,
            endpoints: endpoints.ok_or(CryptoError::InvalidPairingUri)?,
        })
    }
}

#[must_use]
pub fn sas_code(handshake_hash: &[u8; 32]) -> u32 {
    let digest = sha256(&[Domain::Sas.prefix(), handshake_hash]);
    u32::from_be_bytes([digest[0], digest[1], digest[2], digest[3]]) % 1_000_000
}
