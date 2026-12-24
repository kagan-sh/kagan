use std::path::PathBuf;

use gpui::{AsyncApp, Context, Entity};
use kg_core::{Requester, WorkspaceHandle};
use kg_domain::{OpError, OpResult, Plugin, PluginId, ThreadId};

use crate::manifest::{Grant, approved};
use crate::source::{Fetched, Source, fetch};
use crate::{PluginHost, Result};

use super::approve::{approve, choose, options};
use super::install::keep;
use crate::host::{Hold, hold, record, start};

pub(in crate::runtime::ops) async fn new(
    _host: &Entity<PluginHost>,
    name: String,
    dir: Option<PathBuf>,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    cx.update(|cx| crate::runtime::app_runtime(cx))
        .spawn_blocking(move || crate::development::new(&name, dir))
        .await
}

pub(in crate::runtime::ops) async fn check(
    host: &Entity<PluginHost>,
    path: PathBuf,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let data_dir = host.read_with(cx, |host, _| host.data_dir.clone());
    cx.update(|cx| crate::runtime::app_runtime(cx))
        .spawn_blocking(move || {
            let warnings = crate::development::check(&path, &data_dir)?;
            Ok(if warnings.is_empty() {
                OpResult::Done
            } else {
                OpResult::Warnings(warnings)
            })
        })
        .await
}

pub(in crate::runtime::ops) async fn share(
    host: &Entity<PluginHost>,
    path: PathBuf,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let data_dir = host.read_with(cx, |host, _| host.data_dir.clone());
    cx.update(|cx| crate::runtime::app_runtime(cx))
        .spawn_blocking(move || crate::share::share(&path, &data_dir))
        .await
}

pub(in crate::runtime::ops) async fn types(
    _host: &Entity<PluginHost>,
    path: PathBuf,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    cx.update(|cx| crate::runtime::app_runtime(cx))
        .spawn_blocking(move || crate::development::types(&path).map(OpResult::Files))
        .await
}

pub(in crate::runtime::ops) async fn reload_enabled(
    host: &Entity<PluginHost>,
    id: PluginId,
    thread_id: Option<ThreadId>,
    requester: Option<Requester>,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let record = record(host, &id, cx)?;
    if !record.enabled {
        return Err(OpError::Invalid(format!("plugin {id} is disabled")));
    }
    reload(host, record, thread_id, requester, cx).await
}

pub(in crate::runtime::ops) async fn logs(
    host: &Entity<PluginHost>,
    id: PluginId,
    after: Option<u64>,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    record(host, &id, cx)?;
    let path = host.read_with(cx, |host, _| kg_core::plugin_log_file(&host.data_dir, &id));
    cx.update(|cx| crate::runtime::app_runtime(cx))
        .spawn_blocking(move || crate::development::logs(&path, after.unwrap_or(0)))
        .await
}

pub(in crate::runtime::ops) async fn enable(
    host: &Entity<PluginHost>,
    id: PluginId,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let record = record(host, &id, cx)?;
    if !record.enabled {
        let mut starting = record;
        starting.enabled = true;
        start(host, &starting, None, cx).await?;
        let workspace = host.read_with(cx, |host, _| host.workspace.clone());
        set_enabled(&workspace, &id, true).await?;
        host.update(cx, |host, _| {
            if let Some(record) = host.records.get_mut(&id) {
                record.enabled = true;
            }
        });
    }
    Ok(OpResult::Done)
}

pub(in crate::runtime::ops) async fn disable(
    host: &Entity<PluginHost>,
    id: PluginId,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    record(host, &id, cx)?;
    let stop = |host: &mut PluginHost, cx: &mut Context<PluginHost>| {
        host.disable_loaded(&id, cx);
        if let Some(record) = host.records.get_mut(&id) {
            record.enabled = false;
        }
    };
    host.update(cx, stop);
    if hold(host, Hold::Lifecycle, cx).await {
        host.update(cx, stop);
    }
    let workspace = host.read_with(cx, |host, _| host.workspace.clone());
    set_enabled(&workspace, &id, false).await?;
    Ok(OpResult::Done)
}

pub(in crate::runtime::ops) async fn remove(
    host: &Entity<PluginHost>,
    id: PluginId,
    thread_id: Option<ThreadId>,
    requester: Option<Requester>,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    record(host, &id, cx)?;
    let question = format!("Remove “{id}”?");
    choose(
        thread_id.as_ref(),
        requester,
        question,
        None,
        options("Remove", kg_core::ConfirmRole::Destructive),
        cx,
    )
    .await?;
    record(host, &id, cx)?;
    let declared = host.read_with(cx, |host, _| {
        host.active
            .get(&id)
            .map_or_default(|active| active.manifest.settings.secrets())
    });
    let paused = host.update(cx, |host, _| host.pause_activation(&id));
    let workspace = host.read_with(cx, |host, _| host.workspace.clone());
    workspace
        .read(|workspace, _| workspace.remove_plugin(id.clone()))?
        .await?;
    paused.commit();
    host.update(cx, |host, _| host.end_activation(&id));
    let data = host.read_with(cx, |host, _| host.plugin_data(&id));
    let store_ids = crate::web_store::read_store_ids(&data);
    host.update(cx, |host, cx| {
        host.clear_runtime_failure(&id);
        host.unload(&id, cx);
        // Drop native pages first. They stay in a UI global until the next frame, and until then
        // `WebKit` refuses `remove_data_store` with `DataStoreInUse`.
        host.drop_pages(&id, &store_ids, cx);
        host.active.remove(&id);
        host.records.remove(&id);
        host.warnings.remove(&id);
        host.identities.remove(&id);
        cx.notify();
    });
    // The native view and its frame mouse listener hold the store until the next draw. Refresh
    // so they let go. A store that is still held keeps its `store.id` file.
    cx.refresh();
    let cleared = crate::web_store::remove_web_stores_after_release(store_ids, cx).await;
    crate::web_store::clear_removed_stores(&data, &cleared.removed);
    let mut warnings = cleared.warnings;
    if let Err(error) = super::rail::forget(&id, cx).await {
        warnings.push(format!(
            "the plugin is removed, but its rail setting was not cleared: {error}"
        ));
    }
    let store = host.read_with(cx, |host, _| host.secrets.clone());
    let forgotten = cx
        .update(|cx| crate::runtime::app_runtime(cx))
        .spawn_blocking(move || store.forget(&id, &declared))
        .await;
    match forgotten {
        Ok(kept) if !kept.is_empty() => warnings.push(format!(
            "the plugin is removed, but the system keychain kept its secrets {}; \
             delete them in the keychain, service kagan",
            kept.join(", ")
        )),
        Err(error) => warnings.push(format!(
            "the plugin is removed, but its secrets were not forgotten: {error}"
        )),
        Ok(_) => {}
    }
    Ok(if warnings.is_empty() {
        OpResult::Done
    } else {
        OpResult::Warnings(warnings)
    })
}

pub(in crate::runtime::ops) async fn dev(
    host: &Entity<PluginHost>,
    path: PathBuf,
    thread_id: Option<ThreadId>,
    requester: Option<Requester>,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let root = cx
        .update(|cx| crate::runtime::app_runtime(cx))
        .spawn_blocking(move || dunce::canonicalize(path))
        .await?;
    let mut record = host
        .read_with(cx, |host, _| {
            host.records
                .values()
                .find(|record| record.root == root && record.commit.is_none())
                .cloned()
        })
        .ok_or_else(|| {
            OpError::NotFound(format!(
                "{} is not an installed local plugin; install it first",
                root.display()
            ))
        })?;
    if !record.enabled {
        return Err(OpError::Invalid(format!(
            "plugin {} is disabled",
            record.id
        )));
    }
    reload(host, record.clone(), thread_id, requester, cx).await?;
    record.source = crate::index::shown(&record.source);
    Ok(OpResult::Plugins(vec![record]))
}

// Reads a local plugin folder the way a reload does, and keeps nothing.
pub(in crate::runtime::ops) async fn fetch_local(
    host: &Entity<PluginHost>,
    root: PathBuf,
    cx: &mut AsyncApp,
) -> Result<Fetched> {
    let data_dir = host.read_with(cx, |host, _| host.data_dir.clone());
    cx.update(|cx| crate::runtime::app_runtime(cx))
        .spawn_blocking(move || {
            let (_keep, never) = async_channel::bounded::<()>(1);
            fetch(
                &Source::Local(root),
                None,
                &PathBuf::new(),
                &data_dir,
                &never,
            )
        })
        .await
}

pub(in crate::runtime::ops) async fn reload(
    host: &Entity<PluginHost>,
    record: Plugin,
    thread_id: Option<ThreadId>,
    requester: Option<Requester>,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    if record.commit.is_some() {
        return Err(OpError::Invalid(format!(
            "plugin {} was installed from git; use `kg plugin update {}` or turn it off and on, not reload",
            record.id, record.id
        )));
    }
    let plugins = kg_core::plugins_dir(&host.read_with(cx, |host, _| host.data_dir.clone()));
    let mut fetched = fetch_local(host, record.root.clone(), cx).await?;
    fetched.commit.clone_from(&record.commit);
    if fetched.discovered.manifest.id != record.id {
        return Err(OpError::Invalid(
            "reload cannot change the plugin id".into(),
        ));
    }
    let grant = Grant::of(&fetched.discovered.manifest);
    let approved = approved(&record)?;
    if !grant.within(&approved) {
        let workspace = host.read_with(cx, |host, _| host.workspace.clone());
        let preview = workspace.read(|workspace, _| workspace.is_preview())?;
        if preview {
            return Err(OpError::Invalid(format!(
                "powers grew ({}); run kg plugin preview start again so the person can approve them",
                grant.added(&approved).join(", ")
            )));
        }
        approve(
            thread_id.as_ref(),
            requester,
            format!(
                "Reload {} ({})?",
                fetched.discovered.manifest.name, record.id
            ),
            None,
            grant.added(&approved),
            "Approve",
            cx,
        )
        .await?;
    }
    let current = self::record(host, &record.id, cx)?;
    if current != record {
        return Err(OpError::Invalid(
            "plugin changed while reload waited; retry it".into(),
        ));
    }
    let result = keep(host, fetched, record.source, grant, &plugins, false, cx).await?;
    let runtime = crate::runtime::async_runtime(cx);
    host.update(cx, |host, _| {
        host.secrets
            .note_later(&record.id, crate::Level::Info, "reloaded", &runtime);
    });
    Ok(result)
}

pub(in crate::runtime::ops) async fn set_enabled(
    workspace: &WorkspaceHandle,
    id: &PluginId,
    enabled: bool,
) -> Result<()> {
    workspace
        .read(|workspace, _| workspace.set_plugin_enabled(id.clone(), enabled))?
        .await
}
