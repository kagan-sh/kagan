use std::ffi::OsStr;

use kg_domain::OpError;
use kg_protocol::PairingUri;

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
