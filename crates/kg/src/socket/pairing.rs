use std::{
    collections::HashMap,
    fmt, fs, io,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use super::host_token::{constant_time_eq, random_hex, replace_private, secure_private_file};

const PAIRING_FILE: &str = "paired_devices.json";
const CHALLENGE_TTL: Duration = Duration::from_secs(300);
const TOKEN_BYTES: usize = 32;
const DEVICE_ID_BYTES: usize = 16;
const CODE_BYTES: usize = 4;
const HASH_LEN: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct DeviceId(String);

impl DeviceId {
    fn generate() -> io::Result<Self> {
        Ok(Self(random_hex(DEVICE_ID_BYTES)?))
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PairedDevice {
    pub(crate) id: DeviceId,
    pub(crate) label: String,
    pub(crate) token_hash: String,
    pub(crate) created_at: SystemTime,
    pub(crate) revoked_at: Option<SystemTime>,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct PairingChallenge {
    pub(crate) code: String,
    pub(crate) expires_at: SystemTime,
    pub(crate) label: String,
}

impl fmt::Debug for PairingChallenge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PairingChallenge")
            .field("code", &"[redacted]")
            .field("expires_at", &self.expires_at)
            .field("label", &self.label)
            .finish()
    }
}

#[derive(Debug)]
pub(crate) struct PairedDevices {
    devices: Vec<PairedDevice>,
    challenges: HashMap<String, PairingChallenge>,
    path: PathBuf,
}

impl PairedDevices {
    pub(crate) fn load_or_create(data_dir: &Path) -> io::Result<Self> {
        kg_core::private_data_folder(data_dir)?;
        let path = data_dir.join(PAIRING_FILE);
        match fs::symlink_metadata(&path) {
            Ok(_) => Self::load(data_dir),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let store = Self {
                    devices: Vec::new(),
                    challenges: HashMap::new(),
                    path,
                };
                store.save()?;
                Ok(store)
            }
            Err(error) => Err(error),
        }
    }

    pub(crate) fn load(data_dir: &Path) -> io::Result<Self> {
        let path = data_dir.join(PAIRING_FILE);
        secure_private_file(&path)?;
        let raw = fs::read(&path)?;
        let devices: Vec<PairedDevice> = serde_json::from_slice(&raw)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        for device in &devices {
            if device.token_hash.len() != HASH_LEN
                || !device
                    .token_hash
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "paired device token hash must be 64 hex characters",
                ));
            }
        }
        Ok(Self {
            devices,
            challenges: HashMap::new(),
            path,
        })
    }

    pub(crate) fn start_pairing(
        &mut self,
        label: impl Into<String>,
        now: SystemTime,
    ) -> PairingChallenge {
        self.prune_challenges(now);
        let mut code = pairing_code();
        while self.challenges.contains_key(&code) {
            code = pairing_code();
        }
        let challenge = PairingChallenge {
            code: code.clone(),
            expires_at: now + CHALLENGE_TTL,
            label: label.into(),
        };
        self.challenges.insert(code, challenge.clone());
        challenge
    }

    pub(crate) fn confirm_pairing(
        &mut self,
        code: &str,
        now: SystemTime,
    ) -> io::Result<(PairedDevice, String)> {
        self.prune_challenges(now);
        let Some(challenge) = self
            .challenges
            .values()
            .find(|challenge| constant_time_eq(challenge.code.as_bytes(), code.as_bytes()))
            .cloned()
        else {
            return Err(invalid_code());
        };
        self.challenges.remove(&challenge.code);
        let token = random_hex(TOKEN_BYTES)?;
        let device = PairedDevice {
            id: DeviceId::generate()?,
            label: challenge.label,
            token_hash: hash_token(&token),
            created_at: now,
            revoked_at: None,
        };
        self.devices.push(device.clone());
        if let Err(error) = self.save() {
            self.devices.pop();
            return Err(error);
        }
        Ok((device, token))
    }

    pub(crate) fn verify_token(&self, token: &str) -> Option<&PairedDevice> {
        let hash = hash_token(token);
        self.devices.iter().find(|device| {
            device.revoked_at.is_none()
                && constant_time_eq(hash.as_bytes(), device.token_hash.as_bytes())
        })
    }

    pub(crate) fn revoke(&mut self, id: &DeviceId, now: SystemTime) -> io::Result<bool> {
        let Some(index) = self.devices.iter().position(|device| &device.id == id) else {
            return Ok(false);
        };
        if self.devices[index].revoked_at.is_some() {
            return Ok(false);
        }
        self.devices[index].revoked_at = Some(now);
        if let Err(error) = self.save() {
            self.devices[index].revoked_at = None;
            return Err(error);
        }
        Ok(true)
    }

    pub(crate) fn list(&self) -> &[PairedDevice] {
        &self.devices
    }

    fn prune_challenges(&mut self, now: SystemTime) {
        self.challenges
            .retain(|_, challenge| challenge.expires_at > now);
    }

    fn save(&self) -> io::Result<()> {
        let bytes = serde_json::to_vec(&self.devices).map_err(io::Error::other)?;
        replace_private(&self.path, &bytes)
    }
}

fn hash_token(token: &str) -> String {
    kg_domain::hex::encode(&Sha256::digest(token.as_bytes()))
}

fn invalid_code() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "invalid or expired pairing code",
    )
}

fn pairing_code() -> String {
    random_hex(CODE_BYTES).unwrap_or_else(|_| std::process::abort())
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use super::*;

    fn now(seconds: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(seconds)
    }

    fn flip_last(token: &str) -> String {
        let mut chars: Vec<char> = token.chars().collect();
        let last = chars.pop().unwrap();
        chars.push(if last == '0' { '1' } else { '0' });
        chars.into_iter().collect()
    }

    #[cfg(unix)]
    fn assert_private(path: &Path) {
        use std::os::unix::fs::PermissionsExt as _;
        assert_eq!(
            std::fs::metadata(path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    #[cfg(not(unix))]
    fn assert_private(_path: &Path) {}

    #[test]
    fn pairing_returns_one_time_token_and_persists_only_its_hash() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = PairedDevices::load_or_create(dir.path()).unwrap();
        let path = dir.path().join(PAIRING_FILE);
        assert_private(&path);
        let at = now(1_000);
        let challenge = store.start_pairing("phone", at);
        assert_eq!(challenge.label, "phone");
        assert_eq!(challenge.code.len(), 8);
        assert_eq!(challenge.expires_at, at + CHALLENGE_TTL);
        let debug = format!("{challenge:?}");
        assert!(debug.contains("[redacted]"));
        assert!(!debug.contains(&challenge.code));

        let (device, token) = store
            .confirm_pairing(&challenge.code, at + Duration::from_secs(1))
            .unwrap();
        assert_eq!(device.label, "phone");
        assert_eq!(device.created_at, at + Duration::from_secs(1));
        assert_eq!(device.revoked_at, None);
        assert_eq!(device.id.as_str().len(), 32);
        assert_eq!(token.len(), 64);
        assert_eq!(device.token_hash, hash_token(&token));
        assert_ne!(device.token_hash, token);
        assert_eq!(store.list(), std::slice::from_ref(&device));
        assert_eq!(store.verify_token(&token), Some(&device));
        assert!(store.verify_token(&flip_last(&token)).is_none());
        assert!(store.verify_token("").is_none());

        let raw = std::fs::read_to_string(&path).unwrap();
        assert!(!raw.contains(&token));
        assert!(raw.contains(&device.token_hash));
        assert_private(&path);
        assert!(store.confirm_pairing(&challenge.code, at).is_err());
        assert_eq!(store.list().len(), 1);
        assert_eq!(store.verify_token(&token), Some(&device));
    }

    #[test]
    fn pairing_reloads_persisted_devices_and_tokens() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = PairedDevices::load_or_create(dir.path()).unwrap();
        let at = now(1_000);
        let challenge = store.start_pairing("phone", at);
        let (device, token) = store.confirm_pairing(&challenge.code, at).unwrap();
        let loaded = PairedDevices::load(dir.path()).unwrap();
        assert_eq!(loaded.list(), std::slice::from_ref(&device));
        assert_eq!(loaded.verify_token(&token), Some(&device));
    }

    #[test]
    fn pairing_rejects_expired_codes_and_prunes_them() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = PairedDevices::load_or_create(dir.path()).unwrap();
        let start = now(2_000);
        let first = store.start_pairing("tablet", start);
        let second = store.start_pairing("laptop", start + CHALLENGE_TTL);
        assert!(!store.challenges.contains_key(&first.code));
        assert!(store.challenges.contains_key(&second.code));
        assert!(
            store
                .confirm_pairing(&first.code, start + CHALLENGE_TTL)
                .is_err()
        );
        assert!(store.challenges.contains_key(&second.code));
        let (device, _) = store
            .confirm_pairing(&second.code, start + CHALLENGE_TTL)
            .unwrap();
        assert_eq!(device.label, "laptop");
        assert!(store.challenges.is_empty());
        let third = store.start_pairing("later", start);
        assert!(
            store
                .confirm_pairing(&third.code, start + CHALLENGE_TTL)
                .is_err()
        );
        assert!(store.challenges.is_empty());
        assert_eq!(store.list().len(), 1);
    }

    #[test]
    fn revocation_is_sticky_and_survives_reload() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = PairedDevices::load_or_create(dir.path()).unwrap();
        let at = now(3_000);
        let first = store.start_pairing("phone", at);
        let (first_device, first_token) = store.confirm_pairing(&first.code, at).unwrap();
        let second = store.start_pairing("tablet", at);
        let (second_device, second_token) = store.confirm_pairing(&second.code, at).unwrap();
        assert_ne!(first_device.id, second_device.id);
        assert_ne!(first_token, second_token);
        assert!(
            store
                .revoke(&first_device.id, at + Duration::from_secs(10))
                .unwrap()
        );
        assert!(
            !store
                .revoke(&first_device.id, at + Duration::from_secs(20))
                .unwrap()
        );
        assert!(!store.revoke(&DeviceId("missing".into()), at).unwrap());
        assert!(store.verify_token(&first_token).is_none());
        assert_eq!(store.verify_token(&second_token), Some(&second_device));
        let revoked = &store.list()[0];
        assert_eq!(revoked.revoked_at, Some(at + Duration::from_secs(10)));
        let mut loaded = PairedDevices::load(dir.path()).unwrap();
        assert!(loaded.verify_token(&first_token).is_none());
        assert_eq!(loaded.list().len(), 2);
        assert_eq!(loaded.verify_token(&second_token), Some(&second_device));
        assert!(loaded.revoke(&second_device.id, at).unwrap());
        assert!(loaded.verify_token(&second_token).is_none());
    }

    #[test]
    fn pairing_rejects_corrupt_stores_and_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let store = PairedDevices::load_or_create(dir.path()).unwrap();
        assert!(store.list().is_empty());
        let path = dir.path().join(PAIRING_FILE);
        std::fs::write(&path, b"not json").unwrap();
        let error = PairedDevices::load(dir.path()).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
        let bad = PairedDevice {
            id: DeviceId("aa".into()),
            label: "x".into(),
            token_hash: "short".into(),
            created_at: UNIX_EPOCH,
            revoked_at: None,
        };
        std::fs::write(
            &path,
            serde_json::to_vec(std::slice::from_ref(&bad)).unwrap(),
        )
        .unwrap();
        let error = PairedDevices::load(dir.path()).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
        #[cfg(unix)]
        {
            let other = tempfile::tempdir().unwrap();
            let target = other.path().join("target.json");
            std::fs::write(&target, b"[]").unwrap();
            let link_dir = tempfile::tempdir().unwrap();
            std::os::unix::fs::symlink(&target, link_dir.path().join(PAIRING_FILE)).unwrap();
            let error = PairedDevices::load_or_create(link_dir.path()).unwrap_err();
            assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
            assert_eq!(std::fs::read(&target).unwrap(), b"[]");
        }
    }
}
