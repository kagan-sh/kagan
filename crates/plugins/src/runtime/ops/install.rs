use std::path::Path;
use std::sync::{Arc, Mutex};

use kg_core::Requester;
use kg_domain::{Op, OpError, OpResult, Plugin, ThreadId, ThreadOp, is_git_source};

use crate::Result;
use crate::manifest::{Grant, OLD_UI_SENTENCE};
use crate::runtime::changes::notify_changed;
use crate::runtime::host::PluginHostHandle;
use crate::source::{Fetched, Source, fetch};

use super::approve::approve;
use crate::host::{Hold, hold, start};

// Holds the install slot. Dropping it frees the slot, even when the install is cancelled, and
// tells the windows, which read the slot from the host.
struct Claim {
    slot: Arc<Mutex<Option<String>>>,
    stops: Arc<Mutex<Option<async_channel::Sender<()>>>>,
}

impl Claim {
    fn take(host: &PluginHostHandle, source: &str) -> Result<Self> {
        let (slot, stops) = {
            let state = host.read(&());
            (state.installing.clone(), state.install_stop.clone())
        };
        if let Some(running) = kg_process::lock(&slot).as_ref() {
            return Err(OpError::Invalid(format!(
                "{running} is already installing; answer it in Questions first"
            )));
        }
        *kg_process::lock(&slot) = Some(crate::index::shown(source));
        notify_changed();
        Ok(Self { slot, stops })
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        kg_process::lock(&self.slot).take();
        kg_process::lock(&self.stops).take();
        notify_changed();
    }
}

pub(in crate::runtime::ops) async fn install(
    host: &PluginHostHandle,
    source: String,
    plugin: Option<String>,
    thread_id: Option<ThreadId>,
    requester: Option<Requester>,
) -> Result<OpResult> {
    let claim = Claim::take(host, &source)?;
    if let Some(thread_id) = &thread_id {
        crate::runtime::dispatch_workspace(
            host,
            Op::Thread(ThreadOp::Get {
                id: thread_id.clone(),
            }),
        )
        .await?;
    }
    let (data_dir, indexes) = {
        let state = host.read(&());
        (state.data_dir.clone(), state.indexes.clone())
    };
    let plugins = kg_core::plugins_dir(&data_dir);
    let (stop, stopped) = async_channel::bounded::<()>(1);
    if crate::index::names_an_index(&source) || is_git_source(&source) {
        *kg_process::lock(&claim.stops) = Some(stop);
        notify_changed();
    }
    let runtime = host.runtime();
    let (source, plugin, listed) = {
        let (indexes, stopped) = (indexes.clone(), stopped.clone());
        runtime
            .spawn_blocking(move || crate::index::resolve(&indexes, source, plugin, &stopped))
            .await?
    };
    let parsed = Source::parse(&source)?;
    let fetched = {
        let plugins = plugins.clone();
        runtime
            .spawn_blocking(move || {
                fetch(
                    &parsed,
                    plugin.as_deref().map(Path::new),
                    &plugins,
                    &data_dir,
                    &stopped,
                )
                .map(|fetched| (parsed, fetched))
            })
            .await
    };
    kg_process::lock(&claim.stops).take();
    notify_changed();
    let (parsed, fetched) = fetched?;
    let manifest = &fetched.discovered.manifest;
    if manifest.outdated().is_some() {
        return Err(OpError::Invalid(OLD_UI_SENTENCE.to_owned()));
    }
    let id = manifest.id.clone();
    if host.read(&()).records.contains_key(&id) {
        return Err(OpError::Invalid(format!(
            "plugin {id} is already installed; use kg plugin update {id}"
        )));
    }
    let grant = Grant::of(manifest);
    approve(
        host,
        thread_id.as_ref(),
        requester,
        format!("Install {} {} ({id})?", manifest.name, manifest.version),
        Some(crate::index::origin(
            &source,
            &fetched.root,
            fetched.commit.as_deref(),
            listed.as_ref(),
            indexes.as_deref().unwrap_or_default(),
        )),
        grant.lines(),
        "Install",
    )
    .await?;
    if host.read(&()).records.contains_key(&id) {
        return Err(OpError::Invalid(format!(
            "plugin {id} was installed while this waited for approval"
        )));
    }
    let source = match parsed {
        Source::Git { .. } => source,
        Source::Local(_) => fetched.root.display().to_string(),
    };
    keep(host, fetched, source, grant, &plugins, true).await
}

pub(in crate::runtime::ops) async fn keep(
    host: &PluginHostHandle,
    fetched: Fetched,
    source: String,
    grant: Grant,
    plugins: &Path,
    create: bool,
) -> Result<OpResult> {
    let commit = fetched.commit.clone();
    let plugins = plugins.to_path_buf();
    let (root, discovered) = host.spawn_blocking(move || fetched.keep(&plugins)).await?;
    let id = discovered.manifest.id.clone();
    let paused = host.update(&mut (), |host, _| host.pause_activation(&id));
    hold(host, Hold::Keep, host).await;
    let approved = serde_json::to_value(&grant)?;
    let skills = if discovered.manifest.outdated().is_some() {
        Vec::new()
    } else {
        discovered.manifest.skills.clone()
    };
    let workspace = host.workspace();
    let kept = workspace
        .read(|workspace, _| {
            workspace.keep_plugin(
                id.clone(),
                root.clone(),
                source.clone(),
                commit.clone(),
                approved.clone(),
                skills.clone(),
            )
        })?
        .await?;
    let record = if let Some(record) = kept {
        record
    } else if create {
        let record = Plugin {
            id: id.clone(),
            root,
            source,
            commit,
            enabled: true,
            approved,
            skills,
            error: None,
            note: None,
            state: None,
        };
        workspace
            .read(|workspace, _| workspace.insert_plugin(record.clone()))?
            .await?;
        record
    } else {
        return Err(OpError::Invalid("plugin was removed".into()));
    };
    host.update(&mut (), |host, cx| {
        host.records.insert(record.id.clone(), record.clone());
        cx.notify();
    });
    paused.commit();
    if record.enabled {
        start(host, &record, Some(discovered), host).await?;
    }
    Ok(OpResult::Done)
}
