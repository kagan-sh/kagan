use std::{collections::BTreeMap, fmt, fs, io, path::Path};

use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use super::host_token::{read_private, replace_private};

const HOSTS_FILE: &str = "hosts.json";

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct HostAlias {
    pub(crate) host_id: String,
    pub(crate) endpoint: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) token: Option<String>,
}

impl fmt::Debug for HostAlias {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HostAlias")
            .field("host_id", &self.host_id)
            .field("endpoint", &self.endpoint)
            .field("token", &self.token.as_ref().map(|_| "[redacted]"))
            .finish()
    }
}

pub(crate) fn load(data_dir: &Path) -> io::Result<BTreeMap<String, HostAlias>> {
    let path = data_dir.join(HOSTS_FILE);
    match fs::symlink_metadata(&path) {
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(error) => return Err(error),
    }
    let raw = read_private(&path)?;
    serde_json::from_slice(&raw).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

pub(crate) fn load_alias(data_dir: &Path, alias: &str) -> io::Result<HostAlias> {
    load(data_dir)?.get(alias).cloned().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            format!("no paired host is named {alias}"),
        )
    })
}

pub(crate) fn save_alias(data_dir: &Path, alias: &str, record: HostAlias) -> io::Result<()> {
    let mut aliases = load(data_dir)?;
    aliases.insert(alias.to_owned(), record);
    write_aliases(data_dir, &aliases)
}

#[cfg(feature = "desktop")]
pub(crate) fn remove_alias(data_dir: &Path, alias: &str) -> io::Result<bool> {
    let mut aliases = load(data_dir)?;
    let removed = aliases.remove(alias).is_some();
    if removed {
        write_aliases(data_dir, &aliases)?;
    }
    Ok(removed)
}

fn write_aliases(data_dir: &Path, aliases: &BTreeMap<String, HostAlias>) -> io::Result<()> {
    crate::data_folder::private_data_folder(data_dir)?;
    let bytes = Zeroizing::new(serde_json::to_vec_pretty(aliases).map_err(io::Error::other)?);
    replace_private(&data_dir.join(HOSTS_FILE), &bytes)
}
