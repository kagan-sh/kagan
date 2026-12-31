use std::{
    io,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Instant,
};

use kg_protocol::{DeviceId, HostId, VerifyingPubkey};

use super::super::host_token::HostToken;
use super::super::identity::HostIdentity;
use super::super::pairing::{HostTrustStore, PairedDevice, PairingChallenge};
use super::session::ActiveSessions;

pub(crate) struct HostAuth {
    data_dir: PathBuf,
    identity: Arc<HostIdentity>,
    paired: Mutex<HostTrustStore>,
    sessions: Arc<ActiveSessions>,
    endpoints: Mutex<Vec<String>>,
}

impl HostAuth {
    pub(crate) fn load_or_create(data_dir: PathBuf) -> io::Result<Self> {
        HostToken::load_or_create(&data_dir)?;
        let identity = Arc::new(HostIdentity::load_or_create(&data_dir)?);
        let paired = HostTrustStore::load_or_create(&data_dir, Arc::clone(&identity))?;
        Ok(Self {
            data_dir,
            identity,
            paired: Mutex::new(paired),
            sessions: Arc::new(ActiveSessions::new()),
            endpoints: Mutex::new(Vec::new()),
        })
    }

    pub(crate) fn identity(&self) -> &Arc<HostIdentity> {
        &self.identity
    }

    pub(crate) fn host_id(&self) -> HostId {
        self.identity.host_id()
    }

    pub(super) fn host_token(&self) -> io::Result<HostToken> {
        HostToken::load(&self.data_dir)
    }

    pub(super) fn paired_device_for_x25519(&self, key: &[u8; 32]) -> Option<PairedDevice> {
        kg_process::lock(&self.paired)
            .device_for_x25519(key)
            .cloned()
    }

    pub(super) fn is_device_active(&self, device_id: &DeviceId) -> bool {
        kg_process::lock(&self.paired).is_device_active(device_id)
    }

    #[cfg(test)]
    pub(crate) fn start_pairing(&self, label: &str) -> io::Result<PairingChallenge> {
        self.start_pairing_with(label, false)
    }

    pub(crate) fn start_pairing_with(
        &self,
        label: &str,
        auto_confirm: bool,
    ) -> io::Result<PairingChallenge> {
        kg_process::lock(&self.paired).start_pairing_with(label, auto_confirm, Instant::now())
    }

    pub(crate) fn confirm_pending(&self, code: &str) -> io::Result<PairedDevice> {
        let device = kg_process::lock(&self.paired).confirm_pending(code, Instant::now())?;
        self.sessions.disconnect_device(&device.id);
        Ok(device)
    }

    #[cfg(feature = "desktop")]
    pub(crate) fn pending_device(&self, code: &str) -> Option<PairedDevice> {
        kg_process::lock(&self.paired).pending_device(code, Instant::now())
    }

    pub(crate) fn redeem_pairing(
        &self,
        ticket: &str,
        device_id: &str,
        label: &str,
        handshake_hash: &[u8; 32],
        signature: &str,
    ) -> io::Result<PairedDevice> {
        let Ok(device_id) = device_id.parse::<DeviceId>() else {
            kg_process::lock(&self.paired).fail_attempt(ticket, Instant::now());
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid paired device id",
            ));
        };
        let pubkey = VerifyingPubkey::from_bytes(*device_id.as_pubkey_bytes());
        let Ok(bytes) = kg_domain::hex::decode(signature) else {
            kg_process::lock(&self.paired).fail_attempt(ticket, Instant::now());
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "pairing signature must be hex",
            ));
        };
        let Ok(signature) = <[u8; 64]>::try_from(bytes) else {
            kg_process::lock(&self.paired).fail_attempt(ticket, Instant::now());
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "pairing signature must be 64 bytes",
            ));
        };
        kg_process::lock(&self.paired).redeem_pairing(
            ticket,
            label,
            handshake_hash,
            pubkey,
            &signature,
            Instant::now(),
        )
    }

    pub(crate) fn revoke_pairing(&self, device_id: &str) -> io::Result<bool> {
        let Ok(id) = device_id.parse::<DeviceId>() else {
            return Ok(false);
        };
        let revoked = kg_process::lock(&self.paired).revoke(&id, std::time::SystemTime::now())?;
        self.sessions.disconnect_device(&id);
        Ok(revoked)
    }

    pub(crate) fn paired_devices(&self) -> Vec<PairedDevice> {
        kg_process::lock(&self.paired).list().to_vec()
    }

    #[cfg(feature = "desktop")]
    pub(crate) fn data_dir(&self) -> &std::path::Path {
        &self.data_dir
    }

    pub(crate) fn active_sessions(&self) -> &Arc<ActiveSessions> {
        &self.sessions
    }

    pub(crate) fn set_endpoint(&self, endpoint: String) {
        let mut endpoints = kg_process::lock(&self.endpoints);
        if !endpoints.contains(&endpoint) {
            endpoints.push(endpoint);
        }
    }

    #[cfg(feature = "desktop")]
    pub(crate) fn clear_endpoints(&self) {
        kg_process::lock(&self.endpoints).clear();
    }

    #[cfg(feature = "desktop")]
    pub(crate) fn clear_pending_pairings(&self) {
        kg_process::lock(&self.paired).clear_pending_pairings();
    }

    pub(super) fn endpoints(&self) -> Vec<String> {
        kg_process::lock(&self.endpoints).clone()
    }
}
