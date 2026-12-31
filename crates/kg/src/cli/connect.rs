use std::ffi::OsStr;
#[cfg(feature = "desktop")]
use std::path::PathBuf;

#[cfg(feature = "desktop")]
use kg_client::NoiseConfig;
use kg_domain::OpError;
use kg_protocol::PairingUri;
#[cfg(feature = "desktop")]
use kg_protocol::{HostId, SigningKeypair, VerifyingPubkey};

use crate::{out, socket::Client};

pub(crate) fn run(target: &str, alias: Option<&str>, json: bool) -> Result<(), OpError> {
    if target.starts_with("kagan://pair?") {
        return pair(target, alias, json);
    }
    let mut client = Client::connect_target(OsStr::new(target))?;
    let host_id = client.host_id()?;
    if let Some(alias) = alias {
        save_address_alias(alias, target, &host_id)?;
    }
    if json {
        out::line(serde_json::json!({ "host_id": host_id, "endpoint": target }))?;
    } else {
        out::line(format!("connected to {host_id}"))?;
    }
    Ok(())
}

fn pair(text: &str, alias: Option<&str>, json: bool) -> Result<(), OpError> {
    let uri = PairingUri::parse(text)
        .map_err(|error| OpError::Invalid(format!("invalid pairing uri: {error}")))?;
    let label = alias.unwrap_or("kg-cli");
    let outcome = Client::pair_with_uri(&uri, alias, label)?;
    if json {
        out::line(serde_json::json!({
            "host_id": outcome.host_id,
            "device_id": outcome.device_id,
            "scope": outcome.scope,
        }))?;
    } else {
        out::line(format!(
            "paired {} as {}",
            outcome.host_id, outcome.device_id
        ))?;
    }
    Ok(())
}

fn save_address_alias(alias: &str, endpoint: &str, host_id: &str) -> Result<(), OpError> {
    let data_dir = crate::data_folder::data_dir_from_env()
        .map_err(|error| OpError::Failed(format!("{error:#}")))?;
    let token = crate::data_folder::non_empty(std::env::var_os("KG_HOST_TOKEN"))
        .and_then(|value| value.to_str().map(|text| text.trim().to_owned()))
        .filter(|text| !text.is_empty())
        .or_else(|| {
            crate::socket::host_token::HostToken::load(&data_dir)
                .ok()
                .map(|token| token.as_str().to_owned())
        });
    let record = crate::socket::hosts::HostAlias {
        host_id: host_id.to_owned(),
        endpoint: endpoint.to_owned(),
        token,
    };
    crate::socket::hosts::save_alias(&data_dir, alias, record)
        .map_err(|error| OpError::Failed(format!("cannot save host alias: {error}")))
}

#[cfg(feature = "desktop")]
pub(crate) struct AppConnection {
    pub(crate) config: NoiseConfig,
    pub(crate) data_dir: PathBuf,
    pub(crate) alias: String,
}

#[cfg(feature = "desktop")]
pub(crate) fn app_config(target: &str, alias: Option<&str>) -> Result<AppConnection, OpError> {
    let data_dir = crate::data_folder::data_dir_from_env()
        .map_err(|error| OpError::Failed(format!("{error:#}")))?;
    let (endpoint, host_id, label) = if target.starts_with("kagan://pair?") {
        let uri = PairingUri::parse(target)
            .map_err(|error| OpError::Invalid(format!("invalid pairing uri: {error}")))?;
        let outcome = Client::pair_with_uri(&uri, alias, "kg-desktop")?;
        let host_id = outcome
            .host_id
            .parse::<HostId>()
            .map_err(|error| OpError::Invalid(format!("invalid host id: {error}")))?;
        let label = alias.map_or_else(|| outcome.host_id.chars().take(12).collect(), str::to_owned);
        (outcome.endpoint, host_id, label)
    } else {
        let record = crate::socket::hosts::load_alias(&data_dir, target).map_err(|_| {
            OpError::Invalid(format!(
                "no paired host is named {target}; pass a pairing uri or pair with --alias"
            ))
        })?;
        let host_id = record
            .host_id
            .parse::<HostId>()
            .map_err(|error| OpError::Invalid(format!("invalid host id: {error}")))?;
        (record.endpoint, host_id, target.to_owned())
    };
    let host_key = VerifyingPubkey::from_bytes(*host_id.as_pubkey_bytes());
    let device = crate::socket::identity::DeviceIdentity::load_or_create(&data_dir)
        .map_err(|error| OpError::Failed(format!("cannot load device identity: {error}")))?;
    let keypair = SigningKeypair::from_seed(*device.keypair().seed());
    Ok(AppConnection {
        config: NoiseConfig::new(endpoint, keypair, host_key),
        data_dir,
        alias: label,
    })
}
