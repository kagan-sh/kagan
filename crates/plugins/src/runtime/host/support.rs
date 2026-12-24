use kg_domain::{OpError, PluginId};

use super::{Hold, PluginHostHandle};

#[cfg(test)]
pub(crate) async fn hold<C: ?Sized>(host: &PluginHostHandle, which: Hold, _cx: &C) -> bool {
    let Some(hold) = host.update(&mut (), |host, _| host.holds.remove(&which)) else {
        return false;
    };
    let _ = hold.recv().await;
    true
}

#[cfg(not(test))]
pub(crate) async fn hold<C: ?Sized>(_host: &PluginHostHandle, _which: Hold, _cx: &C) -> bool {
    false
}

pub(crate) fn record<C: ?Sized>(
    host: &PluginHostHandle,
    id: &PluginId,
    cx: &C,
) -> crate::Result<kg_domain::Plugin> {
    host.read_with(cx, |host, _| host.records.get(id).cloned())
        .ok_or_else(|| OpError::NotFound(format!("plugin {id} is not installed")))
}
