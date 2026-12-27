use std::{
    io,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Instant,
};

use kg_protocol::{DeviceId, HostId, VerifyingPubkey};

use super::super::host_token::HostToken;
use super::super::identity::HostIdentity;
use super::super::local_auth::LocalUiAuth;
use super::super::pairing::{HostTrustStore, PairedDevice, PairingChallenge};
use super::session::ActiveSessions;

pub(crate) struct HostAuth {
    data_dir: PathBuf,
    identity: Arc<HostIdentity>,
    local_ui: Mutex<LocalUiAuth>,
    paired: Mutex<HostTrustStore>,
    sessions: Arc<ActiveSessions>,
    endpoints: Mutex<Vec<String>>,
}

impl HostAuth {
    pub(crate) fn load_or_create(data_dir: PathBuf) -> io::Result<Self> {
        HostToken::load_or_create(&data_dir)?;
        let identity = Arc::new(HostIdentity::load_or_create(&data_dir)?);
        let mut local_ui = LocalUiAuth::new();
        local_ui.rotate();
        let token = local_ui.issue_handshake_token();
        if !local_ui.verify(&token) {
            return Err(io::Error::other("local ui auth nonce does not round-trip"));
        }
        let paired = HostTrustStore::load_or_create(&data_dir, Arc::clone(&identity))?;
        Ok(Self {
            data_dir,
            identity,
            local_ui: Mutex::new(local_ui),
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

    pub(super) fn verify_local_ui(&self, token: &str) -> bool {
        kg_process::lock(&self.local_ui).verify(token)
    }

    pub(super) fn verify_paired(&self, token: &str) -> bool {
        kg_process::lock(&self.paired).verify_token(token).is_some()
    }

    pub(super) fn paired_device_for_token(&self, token: &str) -> Option<PairedDevice> {
        kg_process::lock(&self.paired).verify_token(token).cloned()
    }

    pub(super) fn paired_device_for_x25519(&self, key: &[u8; 32]) -> Option<PairedDevice> {
        kg_process::lock(&self.paired)
            .device_for_x25519(key)
            .cloned()
    }

    pub(super) fn start_pairing(&self, label: &str) -> io::Result<PairingChallenge> {
        kg_process::lock(&self.paired).start_pairing(label, Instant::now())
    }

    pub(super) fn confirm_pairing(&self, code: &str) -> io::Result<(PairedDevice, String)> {
        kg_process::lock(&self.paired).confirm_pairing(code, Instant::now())
    }

    pub(super) fn redeem_pairing(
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

    pub(super) fn revoke_pairing(&self, device_id: &str) -> io::Result<bool> {
        let Ok(id) = device_id.parse::<DeviceId>() else {
            return Ok(false);
        };
        let revoked = kg_process::lock(&self.paired).revoke(&id, std::time::SystemTime::now())?;
        if revoked {
            self.sessions.disconnect_device(&id);
        }
        Ok(revoked)
    }

    pub(super) fn paired_devices(&self) -> Vec<PairedDevice> {
        kg_process::lock(&self.paired).list().to_vec()
    }

    pub(super) fn active_sessions(&self) -> &Arc<ActiveSessions> {
        &self.sessions
    }

    pub(crate) fn set_endpoint(&self, endpoint: String) {
        let mut endpoints = kg_process::lock(&self.endpoints);
        if !endpoints.contains(&endpoint) {
            endpoints.push(endpoint);
        }
    }

    pub(super) fn endpoints(&self) -> Vec<String> {
        kg_process::lock(&self.endpoints).clone()
    }

    #[cfg(test)]
    pub(crate) fn local_ui_token(&self) -> String {
        kg_process::lock(&self.local_ui).issue_handshake_token()
    }
}
