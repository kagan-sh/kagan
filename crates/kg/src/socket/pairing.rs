use std::{
    collections::HashMap,
    fmt, fs, io,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

use kg_protocol::{DeviceId, DeviceScope, Domain, SigningKeypair, VerifyingPubkey, redeem_payload};
use serde::{Deserialize, Serialize};

use super::host_token::{constant_time_eq, random_hex, replace_private, secure_private_file};
use super::identity::HostIdentity;

const PAIRING_FILE: &str = "paired_devices.json";
pub(crate) const PAIRING_TTL: Duration = Duration::from_secs(180);
pub(crate) const MAX_PAIRING_TICKETS: usize = 4;
pub(crate) const MAX_PAIRING_ATTEMPTS: u8 = 5;
const TICKET_BYTES: usize = 16;
const CODE_BYTES: usize = 4;
const MAX_LABEL_LEN: usize = 128;
const STORE_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PairedDevice {
    pub(crate) id: DeviceId,
    pub(crate) pubkey: VerifyingPubkey,
    pub(crate) scope: DeviceScope,
    pub(crate) label: String,
    pub(crate) created_at: SystemTime,
    pub(crate) revoked_at: Option<SystemTime>,
}

impl PairedDevice {
    pub(crate) fn is_active(&self) -> bool {
        self.revoked_at.is_none()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct PairingChallenge {
    pub(crate) ticket: String,
    pub(crate) code: String,
    pub(crate) expires_at: Instant,
    pub(crate) label: String,
}

impl fmt::Debug for PairingChallenge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PairingChallenge")
            .field("ticket", &"[redacted]")
            .field("code", &"[redacted]")
            .field("expires_at", &self.expires_at)
            .field("label", &self.label)
            .finish()
    }
}

#[derive(Clone)]
struct PendingTicket {
    code: String,
    expires_at: Instant,
    label: String,
    attempts: u8,
    auto_confirm: bool,
}

pub(crate) struct HostTrustStore {
    devices: Vec<PairedDevice>,
    challenges: HashMap<String, PendingTicket>,
    pending: HashMap<String, (PairedDevice, Instant)>,
    path: PathBuf,
    identity: Arc<HostIdentity>,
}

impl fmt::Debug for HostTrustStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HostTrustStore")
            .field("devices", &self.devices.len())
            .field("challenges", &self.challenges.len())
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct SignedStore {
    version: u32,
    devices: Vec<StoredDevice>,
    signature: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct StoredDevice {
    id: DeviceId,
    pubkey: String,
    scope: DeviceScope,
    label: String,
    created_at: SystemTime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    revoked_at: Option<SystemTime>,
}

#[derive(Serialize)]
struct TrustPayload<'a> {
    version: u32,
    devices: &'a [StoredDevice],
}

impl HostTrustStore {
    pub(crate) fn load_or_create(data_dir: &Path, identity: Arc<HostIdentity>) -> io::Result<Self> {
        kg_core::private_data_folder(data_dir)?;
        let path = data_dir.join(PAIRING_FILE);
        match fs::symlink_metadata(&path) {
            Ok(_) => Self::load(data_dir, identity),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let store = Self {
                    devices: Vec::new(),
                    challenges: HashMap::new(),
                    pending: HashMap::new(),
                    path,
                    identity,
                };
                store.save()?;
                Ok(store)
            }
            Err(error) => Err(error),
        }
    }

    pub(crate) fn load(data_dir: &Path, identity: Arc<HostIdentity>) -> io::Result<Self> {
        let path = data_dir.join(PAIRING_FILE);
        secure_private_file(&path)?;
        let raw = fs::read(&path)?;
        let stored: SignedStore = serde_json::from_slice(&raw)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        if stored.version != STORE_VERSION {
            return Err(invalid("unsupported paired devices store version"));
        }
        let payload = payload_bytes(stored.version, &stored.devices)?;
        let signature = decode_signature(&stored.signature)?;
        identity
            .verifying_key()
            .verify_strict(Domain::TrustStore, &payload, &signature)
            .map_err(|_| invalid("paired devices store signature does not verify"))?;
        let devices = stored
            .devices
            .iter()
            .map(StoredDevice::to_device)
            .collect::<io::Result<Vec<_>>>()?;
        Ok(Self {
            devices,
            challenges: HashMap::new(),
            pending: HashMap::new(),
            path,
            identity,
        })
    }

    #[cfg(test)]
    pub(crate) fn start_pairing(
        &mut self,
        label: impl Into<String>,
        now: Instant,
    ) -> io::Result<PairingChallenge> {
        self.start_pairing_with(label, false, now)
    }

    pub(crate) fn start_pairing_with(
        &mut self,
        label: impl Into<String>,
        auto_confirm: bool,
        now: Instant,
    ) -> io::Result<PairingChallenge> {
        self.prune(now);
        if self.challenges.len() >= MAX_PAIRING_TICKETS {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "at most four pairing tickets may be active",
            ));
        }
        let label = normalize_label(&label.into())?;
        let ticket = self.fresh_ticket()?;
        let code = self.fresh_code()?;
        let expires_at = now + PAIRING_TTL;
        let challenge = PairingChallenge {
            ticket: ticket.clone(),
            code: code.clone(),
            expires_at,
            label: label.clone(),
        };
        self.challenges.insert(
            ticket,
            PendingTicket {
                code,
                expires_at,
                label,
                attempts: 0,
                auto_confirm,
            },
        );
        Ok(challenge)
    }

    pub(crate) fn confirm_pairing(
        &mut self,
        code: &str,
        now: Instant,
    ) -> io::Result<(PairedDevice, String)> {
        self.prune(now);
        let pending_key = self
            .pending
            .iter()
            .find(|(key, (device, _))| key.as_str() == code || device.id.to_string() == code)
            .map(|(key, _)| key.clone());
        if let Some(key) = pending_key
            && let Some((mut device, _)) = self.pending.remove(&key)
        {
            device.scope = DeviceScope::Operator;
            self.install_device(device.clone(), "")?;
            return Ok((device, String::new()));
        }
        let found = self
            .challenges
            .iter()
            .find(|(_, pending)| constant_time_eq(pending.code.as_bytes(), code.as_bytes()))
            .map(|(ticket, pending)| (ticket.clone(), pending.label.clone()));
        let Some((ticket, label)) = found else {
            return Err(invalid_code());
        };
        let keypair = SigningKeypair::generate();
        let token = kg_domain::hex::encode(keypair.seed());
        let now_wall = SystemTime::now();
        let device = PairedDevice {
            id: keypair.verifying_key().device_id(),
            pubkey: keypair.verifying_key(),
            scope: DeviceScope::Operator,
            label,
            created_at: now_wall,
            revoked_at: None,
        };
        self.challenges.remove(&ticket);
        self.install_device(device.clone(), &ticket)?;
        Ok((device, token))
    }

    pub(crate) fn redeem_pairing(
        &mut self,
        ticket: &str,
        label: &str,
        handshake_hash: &[u8; 32],
        pubkey: VerifyingPubkey,
        signature: &[u8; 64],
        now: Instant,
    ) -> io::Result<PairedDevice> {
        self.prune(now);
        let Some(found) = self.find_ticket(ticket) else {
            return Err(invalid_code());
        };
        let chosen_label = found.1.label.clone();
        let code = found.1.code.clone();
        let Ok(stored_label) = normalize_label(&chosen_label) else {
            self.fail_ticket(&found.0);
            return Err(invalid("invalid device label"));
        };
        let device_id = pubkey.device_id();
        let payload = redeem_payload(handshake_hash, ticket, &device_id, label);
        if pubkey
            .verify_strict(Domain::PairRedeem, &payload, signature)
            .is_err()
        {
            self.fail_ticket(&found.0);
            return Err(invalid("pairing signature does not verify"));
        }
        let device = PairedDevice {
            id: device_id,
            pubkey,
            scope: DeviceScope::Viewer,
            label: stored_label,
            created_at: SystemTime::now(),
            revoked_at: None,
        };
        self.challenges.remove(&found.0);
        if found.1.auto_confirm {
            let mut device = device;
            device.scope = DeviceScope::Operator;
            self.install_device(device.clone(), "")?;
            return Ok(device);
        }
        self.pending
            .insert(code, (device.clone(), now + PAIRING_TTL));
        Ok(device)
    }

    pub(crate) fn fail_attempt(&mut self, ticket: &str, now: Instant) {
        self.prune(now);
        if let Some((key, _)) = self.find_ticket(ticket) {
            self.fail_ticket(&key);
        }
    }

    pub(crate) fn revoke(&mut self, id: &DeviceId, now: SystemTime) -> io::Result<bool> {
        let Some(index) = self.devices.iter().position(|device| &device.id == id) else {
            return Ok(false);
        };
        if self.devices[index].revoked_at.is_some() {
            return Ok(false);
        }
        let previous = self.devices[index].revoked_at;
        self.devices[index].revoked_at = Some(now);
        if let Err(error) = self.save() {
            self.devices[index].revoked_at = previous;
            return Err(error);
        }
        Ok(true)
    }

    pub(crate) fn list(&self) -> &[PairedDevice] {
        &self.devices
    }

    pub(crate) fn verify_token(&self, token: &str) -> Option<&PairedDevice> {
        if token.len() != 64 || !token.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        let bytes = kg_domain::hex::decode(token).ok()?;
        let seed = <[u8; 32]>::try_from(bytes.as_slice()).ok()?;
        let keypair = SigningKeypair::from_seed(seed);
        self.verify_pubkey(&keypair.verifying_key())
    }

    pub(crate) fn verify_pubkey(&self, key: &VerifyingPubkey) -> Option<&PairedDevice> {
        self.devices
            .iter()
            .find(|device| device.is_active() && device.pubkey == *key)
    }

    pub(crate) fn device_for_x25519(&self, static_key: &[u8; 32]) -> Option<&PairedDevice> {
        self.devices.iter().find(|device| {
            device.is_active()
                && device
                    .pubkey
                    .x25519_public_bytes()
                    .is_ok_and(|public| public == *static_key)
        })
    }

    fn find_ticket(&self, ticket: &str) -> Option<(String, PendingTicket)> {
        if let Some(pending) = self.challenges.get(ticket) {
            return Some((ticket.to_owned(), pending.clone()));
        }
        self.challenges
            .iter()
            .find(|(_, pending)| constant_time_eq(pending.code.as_bytes(), ticket.as_bytes()))
            .map(|(key, pending)| (key.clone(), pending.clone()))
    }

    fn fail_ticket(&mut self, ticket: &str) {
        let remove = match self.challenges.get_mut(ticket) {
            Some(pending) => {
                pending.attempts = pending.attempts.saturating_add(1);
                pending.attempts >= MAX_PAIRING_ATTEMPTS
            }
            None => false,
        };
        if remove {
            self.challenges.remove(ticket);
        }
    }

    fn install_device(&mut self, device: PairedDevice, ticket: &str) -> io::Result<()> {
        let previous_devices = self.devices.clone();
        self.devices.retain(|existing| existing.id != device.id);
        self.devices.push(device);
        if let Err(error) = self.save() {
            self.devices = previous_devices;
            self.challenges.remove(ticket);
            return Err(error);
        }
        Ok(())
    }

    fn fresh_ticket(&self) -> io::Result<String> {
        for _ in 0..8 {
            let ticket = random_hex(TICKET_BYTES)?;
            if !self.challenges.contains_key(&ticket) {
                return Ok(ticket);
            }
        }
        Err(invalid("could not allocate a pairing ticket"))
    }

    fn fresh_code(&self) -> io::Result<String> {
        for _ in 0..8 {
            let mut bytes = [0_u8; CODE_BYTES];
            getrandom::fill(&mut bytes).map_err(|error| io::Error::other(error.to_string()))?;
            let code = format!("{:06}", u32::from_be_bytes(bytes) % 1_000_000);
            if !self.challenges.values().any(|pending| pending.code == code) {
                return Ok(code);
            }
        }
        Err(invalid("could not allocate a pairing code"))
    }

    fn prune(&mut self, now: Instant) {
        self.challenges
            .retain(|_, pending| pending.expires_at > now);
        self.pending.retain(|_, (_, expires_at)| *expires_at > now);
    }

    fn save(&self) -> io::Result<()> {
        let stored = self
            .devices
            .iter()
            .map(StoredDevice::from_device)
            .collect::<io::Result<Vec<_>>>()?;
        let payload = payload_bytes(STORE_VERSION, &stored)?;
        let signature = self.identity.sign(Domain::TrustStore, &payload);
        let bytes = serde_json::to_vec(&SignedStore {
            version: STORE_VERSION,
            devices: stored,
            signature: kg_domain::hex::encode(&signature),
        })
        .map_err(io::Error::other)?;
        replace_private(&self.path, &bytes)
    }
}

impl StoredDevice {
    fn from_device(device: &PairedDevice) -> io::Result<Self> {
        let label = normalize_label(&device.label)?;
        Ok(Self {
            id: device.id,
            pubkey: kg_domain::hex::encode(device.pubkey.as_bytes()),
            scope: device.scope,
            label,
            created_at: device.created_at,
            revoked_at: device.revoked_at,
        })
    }

    fn to_device(&self) -> io::Result<PairedDevice> {
        let bytes = kg_domain::hex::decode(&self.pubkey)
            .map_err(|_| invalid("paired device key is not hex"))?;
        let key_bytes: [u8; 32] = bytes
            .try_into()
            .map_err(|_| invalid("paired device key must be 32 bytes"))?;
        let pubkey = VerifyingPubkey::from_bytes(key_bytes);
        if pubkey.device_id() != self.id {
            return Err(invalid("paired device id does not match its key"));
        }
        let label = normalize_label(&self.label)?;
        Ok(PairedDevice {
            id: self.id,
            pubkey,
            scope: self.scope,
            label,
            created_at: self.created_at,
            revoked_at: self.revoked_at,
        })
    }
}

fn payload_bytes(version: u32, devices: &[StoredDevice]) -> io::Result<Vec<u8>> {
    serde_json::to_vec(&TrustPayload { version, devices }).map_err(io::Error::other)
}

fn decode_signature(text: &str) -> io::Result<[u8; 64]> {
    let bytes = kg_domain::hex::decode(text)
        .map_err(|_| invalid("paired devices store signature is not hex"))?;
    bytes
        .try_into()
        .map_err(|_| invalid("paired devices store signature must be 64 bytes"))
}

fn normalize_label(label: &str) -> io::Result<String> {
    let trimmed = label.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_LABEL_LEN {
        return Err(invalid("device label must be 1 to 128 bytes"));
    }
    Ok(trimmed.to_owned())
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn invalid_code() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "invalid or expired pairing ticket",
    )
}

#[cfg(test)]
#[path = "pairing_test.rs"]
mod tests;
