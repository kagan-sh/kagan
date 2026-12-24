#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use kg_core::{Requester, seed_preview, seed_preview_interactive};
use kg_domain::{OpError, OpResult, Plugin, PluginPreview, PluginPreviewOp, PreviewId, ThreadId};
use kg_process::Process;

use crate::Result;
use crate::host::{Hold, hold};
use crate::manifest::{Grant, OLD_UI_SENTENCE};
use crate::runtime::host::PluginHostHandle;
use crate::runtime::preview::{self, Running};

use super::approve::{approve, refuse_in_preview};
use super::develop::fetch_local;

pub(in crate::runtime::ops) async fn run(
    host: &PluginHostHandle,
    op: PluginPreviewOp,
    requester: Option<Requester>,
) -> Result<OpResult> {
    match op {
        PluginPreviewOp::Start {
            path,
            thread_id,
            interactive_approvals,
        } => start(host, path, thread_id, interactive_approvals, requester).await,
        PluginPreviewOp::Stop { id } => stop(host, id).await,
        PluginPreviewOp::List => Ok(list(host)),
    }
}

// Approval comes first, so nothing is made for a plugin the person did not approve. The new
// preview is built under a reserved id, and it replaces the thread's old one only once it answers.
async fn start(
    host: &PluginHostHandle,
    path: PathBuf,
    thread_id: Option<ThreadId>,
    interactive_approvals: bool,
    requester: Option<Requester>,
) -> Result<OpResult> {
    refuse_in_preview(host)?;
    let runtime = host.runtime();
    let root = runtime
        .spawn_blocking(move || dunce::canonicalize(path))
        .await?;
    let fetched = fetch_local(host, root).await?;
    let manifest = &fetched.discovered.manifest;
    if manifest.outdated().is_some() {
        return Err(OpError::Invalid(OLD_UI_SENTENCE.to_owned()));
    }
    let grant = Grant::of(manifest);
    let data_dir = host.read(&()).data_dir.clone();
    let id = preview::new_id();
    let folder = preview::folder(&data_dir, &id);
    let socket = preview::socket_for(&folder);
    #[cfg(unix)]
    {
        preview::check_socket_length(&socket)?;
    }
    approve(
        host,
        thread_id.as_ref(),
        requester,
        format!(
            "Preview {} {} ({}) in a hidden kagan?",
            manifest.name, manifest.version, manifest.id
        ),
        None,
        grant.lines(),
        "Preview",
    )
    .await?;
    let plugin = Plugin {
        id: manifest.id.clone(),
        root: fetched.root.clone(),
        source: fetched.root.display().to_string(),
        commit: None,
        enabled: true,
        approved: serde_json::to_value(&grant)?,
        skills: manifest.skills.clone(),
        error: None,
        note: None,
        state: None,
    };
    let info = PluginPreview {
        id: id.clone(),
        plugin: manifest.id.clone(),
        name: manifest.name.clone(),
        thread_id,
        path: fetched.root.clone(),
        data_dir: folder.join("data"),
        socket,
    };
    host.update(&mut (), |host, _| host.previews.reserve(id.clone()));
    let built = build(host, &info, &folder, plugin, interactive_approvals).await;
    host.update(&mut (), |host, _| host.previews.release(&id));
    let (app, watch) = match built {
        Ok(processes) => processes,
        Err(error) => {
            // The error already says what the log ends with, so the folder can go.
            drop(preview::remove(&folder));
            return Err(error);
        }
    };
    let (exe, old) = host.update(&mut (), |host, _| {
        let exe = host.previews.exe.clone();
        let old = host
            .previews
            .replace(Running::new(info.clone(), folder, app, watch));
        (exe, old)
    });
    if let Some(old) = old {
        drop(preview::shut_down_later(old, &exe, &runtime));
    }
    Ok(OpResult::PluginPreview(info))
}

// Prepares the folder, then starts the preview's app and its watch.
async fn build(
    host: &PluginHostHandle,
    info: &PluginPreview,
    folder: &Path,
    plugin: Plugin,
    interactive_approvals: bool,
) -> Result<(Process, Process)> {
    prepare(host, info, folder, plugin, interactive_approvals).await?;
    boot(host, info, folder).await
}

// Sweeps leftover folders, makes this one and seeds it with the plugin. A sweep keeps every folder
// a start has reserved, so it cannot remove this one or another start's.
async fn prepare(
    host: &PluginHostHandle,
    info: &PluginPreview,
    folder: &Path,
    plugin: Plugin,
    interactive_approvals: bool,
) -> Result<()> {
    let (data_dir, keep, exe) = {
        let state = host.read(&());
        (
            state.data_dir.clone(),
            state.previews.ids(),
            state.previews.exe.clone(),
        )
    };
    let folder = folder.to_path_buf();
    let preview_data = info.data_dir.clone();
    host.spawn_blocking(move || -> Result<()> {
        preview::sweep(&exe, &data_dir, &keep)?;
        std::fs::create_dir_all(&folder)?;
        #[cfg(unix)]
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700))?;
        if interactive_approvals {
            seed_preview_interactive(&preview_data, &plugin)
        } else {
            seed_preview(&preview_data, &plugin)
        }
    })
    .await
}

// Starts the app, waits for it to answer `kg open`, then starts the reload watch. The watch must
// still be running a moment later, or the start fails with its log.
async fn boot(
    host: &PluginHostHandle,
    info: &PluginPreview,
    folder: &Path,
) -> Result<(Process, Process)> {
    hold(host, Hold::PreviewStart, host).await;
    let runtime = host.runtime();
    let exe = host.read(&()).previews.exe.clone();
    let app = preview::spawn_app(&exe, folder, &info.data_dir, &info.socket)?;
    let (app, ready) = runtime
        .spawn_blocking({
            let (exe, data, socket, log) = (
                exe.clone(),
                info.data_dir.clone(),
                info.socket.clone(),
                folder.to_path_buf(),
            );
            move || {
                let mut app = app;
                let ready = preview::wait_ready(&exe, &data, &socket, &log, &mut app);
                (app, ready)
            }
        })
        .await;
    ready?;
    let mut watch = preview::spawn_watch(&exe, &info.path, folder, &info.data_dir, &info.socket)?;
    runtime.timer(Duration::from_millis(500)).await;
    if watch.child().try_status()?.is_some() {
        return Err(preview::stopped_message(
            "the preview's reload watch stopped at once",
            folder,
        ));
    }
    Ok((app, watch))
}

// Ends the preview under this id, and says which ones run when it is not one of them.
async fn stop(host: &PluginHostHandle, id: PreviewId) -> Result<OpResult> {
    refuse_in_preview(host)?;
    let (removed, exe) = host.update(&mut (), |host, _| {
        let exe = host.previews.exe.clone();
        (host.previews.remove(&id), exe)
    });
    let Some(running) = removed else {
        let running: Vec<String> = host
            .read(&())
            .previews
            .infos()
            .iter()
            .map(|info| info.id.to_string())
            .collect();
        let listed = if running.is_empty() {
            "none is running".to_owned()
        } else {
            format!("running: {}", running.join(", "))
        };
        return Err(OpError::NotFound(format!("no preview {id}; {listed}")));
    };
    host.spawn_blocking(move || preview::shut_down(running, &exe))
        .await?;
    Ok(OpResult::Done)
}

// Shows only previews that still run. One whose app or watch has exited is ended and its folder
// removed.
fn list(host: &PluginHostHandle) -> OpResult {
    let (dead, exe) = host.update(&mut (), |host, _| {
        let exe = host.previews.exe.clone();
        (host.previews.take_where(exited), exe)
    });
    if !dead.is_empty() {
        host.spawn_blocking(move || {
            for running in dead {
                drop(preview::shut_down(running, &exe));
            }
        })
        .detach();
    }
    OpResult::PluginPreviews(host.read(&()).previews.infos())
}

fn exited(running: &mut Running) -> bool {
    running.app_exited() || running.watch_exited()
}
