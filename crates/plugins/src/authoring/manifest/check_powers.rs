use std::collections::BTreeSet;
use std::path::Path;

use super::fetch::{
    self, FetchKind, LOCAL_FETCH_CAP, MAX_SIDECAR, MAX_SIDECAR_PORTS, parse_fetch_host,
};
use super::roots::read_root;
use super::{Error, Manifest, programs};

impl Manifest {
    pub(super) fn check_native(&self, data_dir: &Path) -> Result<(), Error> {
        for program in &self.powers.run {
            programs::check_program(program, data_dir)?;
        }
        Ok(())
    }

    pub(super) fn check_sidecar(&self, data_dir: &Path) -> Result<(), Error> {
        let entries = &self.powers.sidecar;
        if entries.len() > MAX_SIDECAR {
            return Err(Error::Invalid(format!(
                "at most {MAX_SIDECAR} sidecar entries"
            )));
        }
        let local_ports: BTreeSet<u16> = self
            .powers
            .fetch
            .iter()
            .filter_map(|fetch| match fetch.kind() {
                Ok(FetchKind::Loopback { port, .. }) => Some(port),
                _ => None,
            })
            .collect();
        let mut programs = BTreeSet::new();
        for entry in entries {
            if !programs.insert(entry.program.as_str()) {
                return Err(Error::Invalid(format!(
                    "sidecar {} is listed twice",
                    entry.program
                )));
            }
            if !(1..=MAX_SIDECAR_PORTS).contains(&entry.ports.len()) {
                return Err(Error::Invalid(format!(
                    "sidecar {} needs 1 to {MAX_SIDECAR_PORTS} ports",
                    entry.program
                )));
            }
            if let Some(port) = entry.ports.iter().find(|port| !local_ports.contains(port)) {
                return Err(Error::Invalid(format!(
                    "sidecar {} port {port} needs a matching loopback fetch entry",
                    entry.program
                )));
            }
            programs::check_sidecar_program(entry, data_dir)?;
        }
        Ok(())
    }

    pub(super) fn check_downloads(&self) -> Result<(), Error> {
        let mut seen = BTreeSet::new();
        for download in &self.powers.downloads {
            if let Some(fetch::LocalHost::IpLiteral) = fetch::local_host(&download.host) {
                return Err(Error::Invalid(format!(
                    "downloads host {:?} must be a hostname, not an IP literal",
                    download.host
                )));
            }
            if !matches!(parse_fetch_host(&download.host), Ok(FetchKind::Remote)) {
                return Err(Error::Invalid(format!(
                    "downloads host {:?} must be a remote hostname, like api.github.com",
                    download.host
                )));
            }
            if !(1..=fetch::HARD_MAX_DOWNLOAD_BYTES).contains(&download.max_bytes) {
                return Err(Error::Invalid(format!(
                    "downloads from {} allows 1 to {} bytes, not {}",
                    download.host,
                    fetch::HARD_MAX_DOWNLOAD_BYTES,
                    download.max_bytes
                )));
            }
            if !seen.insert(download.host.to_ascii_lowercase()) {
                return Err(Error::Invalid(format!(
                    "downloads lists {} twice",
                    download.host
                )));
            }
        }
        Ok(())
    }

    pub(super) fn check_fetch(&self) -> Result<(), Error> {
        let mut local = 0;
        for fetch in &self.powers.fetch {
            if let Some(fetch::LocalHost::IpLiteral) = fetch::local_host(&fetch.host) {
                return Err(Error::Invalid(format!(
                    "fetch host {:?} must be a hostname, not an IP literal",
                    fetch.host
                )));
            }
            if matches!(fetch.kind()?, FetchKind::Loopback { .. }) {
                local += 1;
                if local > LOCAL_FETCH_CAP {
                    return Err(Error::Invalid(format!(
                        "at most {LOCAL_FETCH_CAP} local fetch entries"
                    )));
                }
            }
        }
        Ok(())
    }

    pub(super) fn check_calls(&self) -> Result<(), Error> {
        if self.powers.calls.contains(&self.id) {
            return Err(Error::Invalid("a plugin cannot call itself".into()));
        }
        Ok(())
    }

    pub(super) fn check_read(&self, data_dir: &Path) -> Result<(), Error> {
        for entry in &self.powers.read {
            read_root(entry, data_dir)?;
        }
        Ok(())
    }
}
