use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::crypto::{
    CryptoError, DeviceId, Domain, HostId, SigningKeypair, VerifyingPubkey, sha256,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ApprovalDigests {
    pub prompt_digest: [u8; 32],
    pub fields_digest: [u8; 32],
}

#[must_use]
pub fn prompt_digest(prompt: &str) -> [u8; 32] {
    let prompt_len = u64::try_from(prompt.len()).unwrap_or(u64::MAX);
    sha256(&[
        b"kagan.v1.approval.prompt\0",
        &prompt_len.to_be_bytes(),
        prompt.as_bytes(),
    ])
}

#[must_use]
pub fn fields_digest(fields: &BTreeMap<String, Value>) -> [u8; 32] {
    let mut canonical = Vec::new();
    canonical_fields(fields, &mut canonical);
    sha256(&[b"kagan.v1.approval.fields\0", &canonical])
}

#[must_use]
pub fn approval_digests(prompt: &str, fields: &BTreeMap<String, Value>) -> ApprovalDigests {
    ApprovalDigests {
        prompt_digest: prompt_digest(prompt),
        fields_digest: fields_digest(fields),
    }
}

fn canonical_fields(fields: &BTreeMap<String, Value>, out: &mut Vec<u8>) {
    out.push(b'{');
    for (index, (key, value)) in fields.iter().enumerate() {
        if index > 0 {
            out.push(b',');
        }
        canonical_json(&Value::String(key.clone()), out);
        out.push(b':');
        canonical_json(value, out);
    }
    out.push(b'}');
}

fn canonical_json(value: &Value, out: &mut Vec<u8>) {
    match value {
        Value::Null => out.push(b'n'),
        Value::Bool(true) => out.extend_from_slice(b"true"),
        Value::Bool(false) => out.extend_from_slice(b"false"),
        Value::Number(number) => out.extend_from_slice(number.to_string().as_bytes()),
        Value::String(text) => {
            if let Ok(encoded) = serde_json::to_string(text) {
                out.extend_from_slice(encoded.as_bytes());
            }
        }
        Value::Array(items) => {
            out.push(b'[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(b',');
                }
                canonical_json(item, out);
            }
            out.push(b']');
        }
        Value::Object(map) => {
            out.push(b'{');
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            for (index, key) in keys.into_iter().enumerate() {
                if index > 0 {
                    out.push(b',');
                }
                if let Some(item) = map.get(key) {
                    canonical_json(&Value::String(key.clone()), out);
                    out.push(b':');
                    canonical_json(item, out);
                }
            }
            out.push(b'}');
        }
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

impl ApprovalReceipt {
    /// # Errors
    /// Returns [`CryptoError::PromptMismatch`] or [`CryptoError::FieldsMismatch`] when the signed
    /// digests do not cover the prompt and fields given.
    pub fn check_digests(
        &self,
        prompt: &str,
        fields: &BTreeMap<String, Value>,
    ) -> Result<(), CryptoError> {
        let expected = approval_digests(prompt, fields);
        if self.prompt_digest != expected.prompt_digest {
            return Err(CryptoError::PromptMismatch);
        }
        if self.fields_digest != expected.fields_digest {
            return Err(CryptoError::FieldsMismatch);
        }
        Ok(())
    }
}
