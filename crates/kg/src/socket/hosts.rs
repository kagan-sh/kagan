use std::{collections::BTreeMap, fs, io, path::Path};

use serde::{Deserialize, Serialize};

use super::host_token::{replace_private, secure_private_file};

const HOSTS_FILE: &str = "hosts.json";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct HostAlias {
    pub(crate) host_id: String,
    pub(crate) endpoint: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) token: Option<String>,
}

pub(crate) fn load(data_dir: &Path) -> io::Result<BTreeMap<String, HostAlias>> {
    let path = data_dir.join(HOSTS_FILE);
    match fs::symlink_metadata(&path) {
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(error) => return Err(error),
    }
    secure_private_file(&path)?;
    let raw = fs::read(&path)?;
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
    kg_core::private_data_folder(data_dir)?;
    let mut aliases = load(data_dir)?;
    aliases.insert(alias.to_owned(), record);
    let bytes = serde_json::to_vec_pretty(&aliases).map_err(io::Error::other)?;
    replace_private(&data_dir.join(HOSTS_FILE), &bytes)
}
