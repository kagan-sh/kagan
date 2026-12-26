use kg_domain::{Op, OpError, OpResult, PluginId, PreferenceOp, RailAction, prefs};
use serde_json::Value;

use crate::Result;
use crate::host::record;
use crate::runtime::host::PluginHostHandle;

// Hiding only moves an icon, and undoing it is one command, so no person is asked. Only hiding
// needs the plugin installed; showing always clears the id, even one whose plugin was deleted.
pub(in crate::runtime::ops) async fn rail(
    host: &PluginHostHandle,
    id: PluginId,
    action: RailAction,
) -> Result<OpResult> {
    if action == RailAction::Hide {
        record(host, &id, host)?;
    }
    edit(host, &id, action).await
}

// Uninstalling drops the entry. Its caller calls this after the plugin is removed.
pub(in crate::runtime::ops) async fn forget(host: &PluginHostHandle, id: &PluginId) -> Result<()> {
    edit(host, id, RailAction::Show).await.map(drop)
}

async fn edit(host: &PluginHostHandle, id: &PluginId, action: RailAction) -> Result<OpResult> {
    let read = crate::runtime::dispatch_workspace(
        host,
        Op::Preference(PreferenceOp::Get {
            key: prefs::RAIL_HIDDEN.to_owned(),
        }),
    );
    let mut hidden: Vec<PluginId> = match read.await? {
        OpResult::Setting(Value::Null) => Vec::new(),
        OpResult::Setting(value) => serde_json::from_value(value)?,
        _ => return Err(OpError::Failed("rail-hidden could not be read".into())),
    };
    hidden.retain(|hidden| hidden != id);
    if action == RailAction::Hide {
        hidden.push(id.clone());
    }
    let value = serde_json::to_value(&hidden)?;
    crate::runtime::dispatch_workspace(
        host,
        Op::Preference(PreferenceOp::Set {
            key: prefs::RAIL_HIDDEN.to_owned(),
            value,
        }),
    )
    .await
}
