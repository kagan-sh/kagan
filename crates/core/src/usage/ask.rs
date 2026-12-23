use kg_domain::{OpResult, UsageOp, UsageView, prefs};

use super::read;
use crate::host::database::{Database, Result};
use crate::workspace::WorkspaceHandle;

async fn enabled(database: &Database) -> bool {
    database
        .call(|store| store.setting(prefs::USAGE_LIMITS))
        .await
        .ok()
        .flatten()
        .and_then(|value| value.as_bool())
        .unwrap_or(prefs::USAGE_LIMITS_DEFAULT)
}

pub(crate) async fn run(
    handle: &WorkspaceHandle,
    database: &Database,
    op: UsageOp,
) -> Result<OpResult> {
    if !enabled(database).await {
        handle.update(|workspace, _| workspace.usage.clear())?;
        return Ok(OpResult::Usage(UsageView {
            enabled: false,
            accounts: Vec::new(),
        }));
    }
    let (asks, sources, started, runtime) = handle.update(|workspace, _| {
        let now = workspace.usage.now();
        (
            workspace.usage.plan(op, now),
            workspace.usage.sources.clone(),
            now,
            workspace.runtime.clone(),
        )
    })?;
    let now = kg_domain::unix_now();
    let reads: Vec<_> = asks
        .into_iter()
        .map(|provider| {
            let sources = sources.clone();
            let task = runtime.spawn(async move {
                crate::blocking::off_thread(move || read(provider, &sources, now)).await
            });
            (provider, task)
        })
        .collect();
    for (provider, task) in reads {
        let answer = task.await;
        handle.update(|workspace, _| {
            workspace.usage.apply(provider, answer, started);
        })?;
    }
    let accounts = handle.read(|workspace, _| workspace.usage.accounts())?;
    Ok(OpResult::Usage(UsageView {
        enabled: true,
        accounts,
    }))
}
