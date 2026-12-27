use std::{io, path::PathBuf, sync::Mutex, time::SystemTime};

use super::super::host_token::HostToken;
use super::super::local_auth::LocalUiAuth;
use super::super::pairing::{PairedDevice, PairedDevices, PairingChallenge};

pub(crate) struct HostAuth {
    data_dir: PathBuf,
    local_ui: Mutex<LocalUiAuth>,
    paired: Mutex<PairedDevices>,
}

impl HostAuth {
    pub(crate) fn load_or_create(data_dir: PathBuf) -> io::Result<Self> {
        HostToken::load_or_create(&data_dir)?;
        let mut local_ui = LocalUiAuth::new();
        local_ui.rotate();
        let token = local_ui.issue_handshake_token();
        if !local_ui.verify(&token) {
            return Err(io::Error::other("local ui auth nonce does not round-trip"));
        }
        let paired = PairedDevices::load_or_create(&data_dir)?;
        Ok(Self {
            data_dir,
            local_ui: Mutex::new(local_ui),
            paired: Mutex::new(paired),
        })
    }

    pub(super) fn host_token(&self) -> io::Result<HostToken> {
        HostToken::load(&self.data_dir)
    }

    pub(super) fn verify_local_ui(&self, token: &str) -> bool {
        kg_process::lock(&self.local_ui).verify(token)
    }

    pub(super) fn verify_paired(&self, token: &str) -> bool {
        PairedDevices::load(&self.data_dir).is_ok_and(|paired| paired.verify_token(token).is_some())
    }

    pub(super) fn start_pairing(&self, label: &str) -> PairingChallenge {
        kg_process::lock(&self.paired).start_pairing(label, SystemTime::now())
    }

    pub(super) fn confirm_pairing(&self, code: &str) -> io::Result<(PairedDevice, String)> {
        kg_process::lock(&self.paired).confirm_pairing(code, SystemTime::now())
    }

    pub(super) fn revoke_pairing(&self, device_id: &str) -> io::Result<bool> {
        let mut paired = kg_process::lock(&self.paired);
        let id = paired
            .list()
            .iter()
            .find(|device| device.id.as_str() == device_id)
            .map(|device| device.id.clone());
        match id {
            Some(id) => paired.revoke(&id, SystemTime::now()),
            None => Ok(false),
        }
    }

    pub(super) fn paired_devices(&self) -> Vec<PairedDevice> {
        kg_process::lock(&self.paired).list().to_vec()
    }

    #[cfg(test)]
    pub(crate) fn local_ui_token(&self) -> String {
        kg_process::lock(&self.local_ui).issue_handshake_token()
    }
}
