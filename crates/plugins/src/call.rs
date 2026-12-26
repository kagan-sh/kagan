use std::future::Future;

use kg_domain::{OpError, PluginId};
use serde_json::Value;

use crate::area::{from_host, to_host};
use crate::ask::ask;
use crate::host::PluginHostHandle;
use crate::jobs::Job;
use crate::module::{HostArguments, HostError, HostValue};
use crate::runtime::context::with_app;

pub(crate) const CALL_CAP: usize = 64 * 1024;

pub(crate) fn call(
    arguments: &HostArguments,
    caller: &PluginId,
) -> Result<impl Future<Output = Result<HostValue, HostError>> + Send + use<>, HostError> {
    let target = PluginId(arguments.string(0)?.to_owned());
    let name = arguments.string(1)?.to_owned();
    let input = from_host(arguments.value(2).unwrap_or(&HostValue::Null));
    let caller = caller.clone();
    let host = with_app(Clone::clone)?;
    let task = host
        .clone()
        .spawn(async move { run(&host, &caller, &target, &name, input).await });
    Ok(async move { task.await.map_err(HostError::new).map(to_host) })
}

async fn run(
    host: &PluginHostHandle,
    caller: &PluginId,
    target: &PluginId,
    name: &str,
    input: Value,
) -> Result<Value, String> {
    if serde_json::to_vec(&input).map_or(true, |bytes| bytes.len() > CALL_CAP) {
        return Err(format!("the input to {target} is larger than 64 KiB"));
    }
    host.read(host).check_call(caller, target, name)?;
    let job = Job::Call {
        name,
        input: &input,
        caller,
    };
    let value = ask(host, target, &job, host)
        .await
        .map_err(|error| OpError::from(error).to_string())??;
    if serde_json::to_vec(&value).map_or(true, |bytes| bytes.len() > CALL_CAP) {
        return Err(format!("the reply from {target} is larger than 64 KiB"));
    }
    Ok(value)
}

impl crate::runtime::host::PluginHost {
    fn check_call(&self, caller: &PluginId, target: &PluginId, name: &str) -> Result<(), String> {
        let approved = self
            .active
            .get(caller)
            .is_some_and(|active| active.grant.powers.calls.contains(target));
        if !approved {
            return Err(format!("plugin {caller} is not approved to call {target}"));
        }
        let Some(active) = self.active.get(target) else {
            return Err(format!("plugin {target} is not enabled"));
        };
        if !active.manifest.exports.iter().any(|export| export == name) {
            return Err(format!("plugin {target} does not export {name}"));
        }
        Ok(())
    }
}
