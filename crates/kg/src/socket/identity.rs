use std::{fs, io, path::Path};

#[cfg(test)]
use kg_protocol::DeviceId;
use kg_protocol::{Domain, HostId, SigningKeypair, VerifyingPubkey};
use zeroize::Zeroizing;

use super::host_token::{read_private, replace_private};

pub(crate) const HOST_KEY_FILE: &str = "host.key";
pub(crate) const DEVICE_KEY_FILE: &str = "device.key";
const KEYRING_SERVICE: &str = "sh.kagan.host";
const KEYRING_HOST_USER: &str = "host-identity";
const KEYRING_DEVICE_USER: &str = "device-identity";
const SEED_BYTES: usize = 32;
const SEED_HEX_LEN: usize = SEED_BYTES * 2;

#[derive(Debug)]
pub(crate) struct HostIdentity {
    keypair: SigningKeypair,
}

impl HostIdentity {
    pub(crate) fn load_or_create(data_dir: &Path) -> io::Result<Self> {
        let keypair = load_or_create_keypair(data_dir, HOST_KEY_FILE, KEYRING_HOST_USER)?;
        Ok(Self { keypair })
    }

    pub(crate) fn host_id(&self) -> HostId {
        self.keypair.verifying_key().host_id()
    }

    pub(crate) fn verifying_key(&self) -> VerifyingPubkey {
        self.keypair.verifying_key()
    }

    pub(crate) fn sign(&self, domain: Domain, message: &[u8]) -> [u8; 64] {
        self.keypair.sign(domain, message)
    }

    pub(crate) fn keypair(&self) -> &SigningKeypair {
        &self.keypair
    }
}

#[derive(Debug)]
pub(crate) struct DeviceIdentity {
    keypair: SigningKeypair,
}

impl DeviceIdentity {
    pub(crate) fn load_or_create(data_dir: &Path) -> io::Result<Self> {
        let keypair = load_or_create_keypair(data_dir, DEVICE_KEY_FILE, KEYRING_DEVICE_USER)?;
        Ok(Self { keypair })
    }

    #[cfg(test)]
    pub(crate) fn device_id(&self) -> DeviceId {
        self.keypair.verifying_key().device_id()
    }

    pub(crate) fn keypair(&self) -> &SigningKeypair {
        &self.keypair
    }
}

fn load_or_create_keypair(
    data_dir: &Path,
    file: &str,
    keyring_user: &str,
) -> io::Result<SigningKeypair> {
    if let Some(seed) = load_keyring_seed(keyring_user)? {
        return Ok(SigningKeypair::from_seed(seed));
    }
    let seed = if let Some(seed) = load_file_seed(data_dir, file)? {
        seed
    } else {
        let seed = random_seed()?;
        write_file_seed(data_dir, file, &seed)?;
        seed
    };
    Ok(SigningKeypair::from_seed(seed))
}

fn load_keyring_seed(user: &str) -> io::Result<Option<[u8; SEED_BYTES]>> {
    let Ok(entry) = keyring_core::Entry::new(KEYRING_SERVICE, user) else {
        return Ok(None);
    };
    match entry.get_secret() {
        Ok(secret) => decode_seed(&secret).map(Some).map_err(|()| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "the host identity keyring secret must be 32 bytes",
            )
        }),
        Err(keyring_core::Error::NoEntry) => {
            let seed = random_seed()?;
            if entry.set_secret(&seed).is_err() {
                return Ok(None);
            }
            Ok(Some(seed))
        }
        Err(_) => Ok(None),
    }
}

fn load_file_seed(data_dir: &Path, file: &str) -> io::Result<Option<[u8; SEED_BYTES]>> {
    let path = data_dir.join(file);
    match fs::symlink_metadata(&path) {
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    }
    let raw = read_private(&path)?;
    let text = std::str::from_utf8(&raw)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?
        .trim();
    if text.len() != SEED_HEX_LEN || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "host identity file must hold 64 hex characters",
        ));
    }
    let bytes = Zeroizing::new(
        kg_domain::hex::decode(text)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.to_string()))?,
    );
    let seed = decode_seed(&bytes)
        .map_err(|()| io::Error::new(io::ErrorKind::InvalidData, "seed length"))?;
    Ok(Some(seed))
}

fn write_file_seed(data_dir: &Path, file: &str, seed: &[u8; SEED_BYTES]) -> io::Result<()> {
    crate::data_folder::private_data_folder(data_dir)?;
    let path = data_dir.join(file);
    let mut line = Zeroizing::new(kg_domain::hex::encode(seed));
    line.push('\n');
    replace_private(&path, line.as_bytes())
}

fn decode_seed(bytes: &[u8]) -> Result<[u8; SEED_BYTES], ()> {
    bytes.try_into().map_err(|_| ())
}

fn random_seed() -> io::Result<[u8; SEED_BYTES]> {
    let mut seed = Zeroizing::new([0_u8; SEED_BYTES]);
    getrandom::fill(&mut *seed).map_err(|error| io::Error::other(error.to_string()))?;
    Ok(*seed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_identity_persists_and_creates_a_private_key_file() {
        let dir = tempfile::tempdir().unwrap();
        let first = HostIdentity::load_or_create(dir.path()).unwrap();
        let second = HostIdentity::load_or_create(dir.path()).unwrap();
        assert_eq!(first.host_id(), second.host_id());
        assert_eq!(first.verifying_key(), second.verifying_key());
        let path = dir.path().join(HOST_KEY_FILE);
        let raw = std::fs::read_to_string(&path).unwrap();
        assert_eq!(raw.trim().len(), 64);
        assert!(raw.trim().bytes().all(|byte| byte.is_ascii_hexdigit()));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        let other = tempfile::tempdir().unwrap();
        let other_id = HostIdentity::load_or_create(other.path()).unwrap();
        assert_ne!(first.host_id(), other_id.host_id());
        let device = DeviceIdentity::load_or_create(dir.path()).unwrap();
        let device_again = DeviceIdentity::load_or_create(dir.path()).unwrap();
        assert_eq!(device.device_id(), device_again.device_id());
        assert_ne!(device.device_id(), first.verifying_key().device_id());
        let message = b"hello";
        let signature = device.keypair().sign(Domain::PairRedeem, message);
        assert_eq!(
            device
                .keypair()
                .verifying_key()
                .verify_strict(Domain::PairRedeem, message, &signature),
            Ok(())
        );
    }

    #[cfg(unix)]
    #[test]
    fn host_identity_refuses_a_symlinked_key_file() {
        let dir = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let target = other.path().join("key");
        std::fs::write(&target, "a".repeat(64)).unwrap();
        std::os::unix::fs::symlink(&target, dir.path().join(HOST_KEY_FILE)).unwrap();
        let error = HostIdentity::load_or_create(dir.path()).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "a".repeat(64));
    }
}
