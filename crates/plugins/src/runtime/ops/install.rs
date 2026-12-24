use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use gpui::{AsyncApp, Entity};
use kg_core::Requester;
use kg_domain::{Op, OpError, OpResult, Plugin, ThreadId, ThreadOp, is_git_source};

use crate::manifest::{Grant, OLD_UI_SENTENCE};
use crate::source::{Fetched, Source, fetch};
use crate::{PluginHost, Result};

use super::approve::approve;
use crate::host::{Hold, hold, start};

// Holds the install slot. Dropping it frees the slot, even when the install is cancelled, and
// tells the windows, which read the slot from the host.
struct Claim {
    slot: Rc<RefCell<Option<String>>>,
    stops: Rc<RefCell<Option<async_channel::Sender<()>>>>,
    host: Entity<PluginHost>,
    cx: AsyncApp,
}

impl Claim {
    fn take(host: &Entity<PluginHost>, source: &str, cx: &mut AsyncApp) -> Result<Self> {
        let (slot, stops) = host.read_with(cx, |host, _| {
            (host.installing.clone(), host.install_stop.clone())
        });
        if let Some(running) = slot.borrow().as_ref() {
            return Err(OpError::Invalid(format!(
                "{running} is already installing; answer it in Questions first"
            )));
        }
        *slot.borrow_mut() = Some(crate::index::shown(source));
        host.update(cx, |_, cx| cx.notify());
        Ok(Self {
            slot,
            stops,
            host: host.clone(),
            cx: cx.clone(),
        })
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        self.slot.borrow_mut().take();
        self.stops.borrow_mut().take();
        let host = self.host.clone();
        self.cx
            .spawn(async move |cx| host.update(cx, |_, cx| cx.notify()))
            .detach();
    }
}

pub(in crate::runtime::ops) async fn install(
    host: &Entity<PluginHost>,
    source: String,
    plugin: Option<String>,
    thread_id: Option<ThreadId>,
    requester: Option<Requester>,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let claim = Claim::take(host, &source, cx)?;
    if let Some(thread_id) = &thread_id {
        cx.update(|cx| {
            crate::runtime::workspace(cx).map_or_else(
                || {
                    kg_core::RuntimeTask::ready(Err(kg_domain::OpError::Failed(
                        "the plugin host is unavailable".into(),
                    )))
                },
                |workspace| {
                    workspace.dispatch(Op::Thread(ThreadOp::Get {
                        id: thread_id.clone(),
                    }))
                },
            )
        })
        .await?;
    }
    let (data_dir, indexes) =
        host.read_with(cx, |host, _| (host.data_dir.clone(), host.indexes.clone()));
    let plugins = kg_core::plugins_dir(&data_dir);
    let (stop, stopped) = async_channel::bounded::<()>(1);
    if crate::index::names_an_index(&source) || is_git_source(&source) {
        *claim.stops.borrow_mut() = Some(stop);
        host.update(cx, |_, cx| cx.notify());
    }
    let runtime = cx.update(|cx| crate::runtime::app_runtime(cx));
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
    claim.stops.borrow_mut().take();
    host.update(cx, |_, cx| cx.notify());
    let (parsed, fetched) = fetched?;
    let manifest = &fetched.discovered.manifest;
    if manifest.outdated().is_some() {
        return Err(OpError::Invalid(OLD_UI_SENTENCE.to_owned()));
    }
    let id = manifest.id.clone();
    if host.read_with(cx, |host, _| host.records.contains_key(&id)) {
        return Err(OpError::Invalid(format!(
            "plugin {id} is already installed; use kg plugin update {id}"
        )));
    }
    let grant = Grant::of(manifest);
    approve(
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
        cx,
    )
    .await?;
    if host.read_with(cx, |host, _| host.records.contains_key(&id)) {
        return Err(OpError::Invalid(format!(
            "plugin {id} was installed while this waited for approval"
        )));
    }
    let source = match parsed {
        Source::Git { .. } => source,
        Source::Local(_) => fetched.root.display().to_string(),
    };
    keep(host, fetched, source, grant, &plugins, true, cx).await
}

pub(in crate::runtime::ops) async fn keep(
    host: &Entity<PluginHost>,
    fetched: Fetched,
    source: String,
    grant: Grant,
    plugins: &Path,
    create: bool,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let commit = fetched.commit.clone();
    let plugins = plugins.to_path_buf();
    let (root, discovered) = cx
        .update(|cx| crate::runtime::app_runtime(cx))
        .spawn_blocking(move || fetched.keep(&plugins))
        .await?;
    let id = discovered.manifest.id.clone();
    let paused = host.update(cx, |host, _| host.pause_activation(&id));
    hold(host, Hold::Keep, cx).await;
    let approved = serde_json::to_value(&grant)?;
    let skills = if discovered.manifest.outdated().is_some() {
        Vec::new()
    } else {
        discovered.manifest.skills.clone()
    };
    let workspace = host.read_with(cx, |host, _| host.workspace.clone());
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
    host.update(cx, |host, cx| {
        host.records.insert(record.id.clone(), record.clone());
        cx.notify();
    });
    paused.commit();
    if record.enabled {
        start(host, &record, Some(discovered), cx).await?;
    }
    Ok(OpResult::Done)
}
