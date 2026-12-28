use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::Duration;

use kg_domain::{ThreadId, prefs};

use crate::Workspace;
use crate::bus::CoreEventBus;
use crate::common::now;
use crate::host::database::{Database, Result};
use crate::runtime::{OrderedRuntime, Runtime, RuntimeTask};
use crate::update::Updater;
use crate::workspace::{
    Envelope, News, Request, WeakWorkspace, WorkspaceCx, WorkspaceHandle, open_data, preview_mode,
};

fn tell_parent(workspace: &mut Workspace, id: &ThreadId, news: News<'_>, cx: &mut WorkspaceCx) {
    crate::thread::notify::tell_parent(workspace, id, news, cx);
}

/// Opens the workspace on `data_dir` with `runtime`. The returned handle drives all workspace work.
///
/// # Errors
/// Returns an error if the data folder or database cannot be opened.
pub fn open_workspace(
    data_dir: PathBuf,
    cli: PathBuf,
    socket: Option<std::ffi::OsString>,
    runtime: Runtime,
) -> RuntimeTask<Result<WorkspaceHandle>> {
    open_with(data_dir, cli, socket, runtime, |_| {})
}

pub(crate) fn open_with(
    data_dir: PathBuf,
    cli: PathBuf,
    socket: Option<std::ffi::OsString>,
    runtime: Runtime,
    prepare: impl FnOnce(&mut Workspace) + Send + 'static,
) -> RuntimeTask<Result<WorkspaceHandle>> {
    open_inner(data_dir, cli, socket, runtime, prepare, |_| {})
}

#[cfg(any(test, feature = "test"))]
pub(crate) fn open_test_with(
    data_dir: PathBuf,
    cli: PathBuf,
    socket: Option<std::ffi::OsString>,
    runtime: Runtime,
    prepare: impl FnOnce(&mut Workspace) + Send + 'static,
    on_ready: impl FnOnce(&WorkspaceHandle) + Send + 'static,
) -> RuntimeTask<Result<WorkspaceHandle>> {
    open_inner(data_dir, cli, socket, runtime, prepare, on_ready)
}

fn open_inner(
    data_dir: PathBuf,
    cli: PathBuf,
    socket: Option<std::ffi::OsString>,
    runtime: Runtime,
    prepare: impl FnOnce(&mut Workspace) + Send + 'static,
    on_ready: impl FnOnce(&WorkspaceHandle) + Send + 'static,
) -> RuntimeTask<Result<WorkspaceHandle>> {
    let spawn_runtime = runtime.clone();
    spawn_runtime.spawn(async move {
        let opened = {
            let data_dir = data_dir.clone();
            runtime.spawn_blocking(move || open_data(&data_dir))
        }
        .await;
        let (store, data_dir) = opened?;
        {
            let data_dir = data_dir.clone();
            runtime
                .spawn_blocking(move || crate::thread::prune_adapters(&data_dir))
                .await;
        }
        let (database, database_task) = Database::new(store, &runtime);
        database
            .call(crate::lifecycle::recovery::interrupted)
            .await?;
        let preview_setting = database.call(|store| store.setting(prefs::PREVIEW)).await?;
        let preview = preview_mode(preview_setting.as_ref());
        let updater = Updater::install(&database, &runtime);
        let (requests, incoming) = async_channel::unbounded::<Envelope>();
        let bus = CoreEventBus::default();
        let preferences = crate::bus::PreferenceBus::default();
        let usage = crate::usage::Cache::new(runtime.clone());
        let operations = OrderedRuntime::new(&runtime)?;
        let workspace = Workspace {
            pending: BTreeMap::new(),
            clock: (now(), runtime.now()),
            runtime: runtime.clone(),
            database,
            data_dir,
            cli,
            socket,
            preview,
            sections: Vec::new(),
            projects: BTreeMap::new(),
            preparing_projects: BTreeMap::new(),
            removing_projects: BTreeSet::new(),
            environments: BTreeMap::new(),
            threads: BTreeMap::new(),
            runs: BTreeMap::new(),
            watching: false,
            quitting: false,
            watch: crate::thread::Watch::new(),
            removing: BTreeSet::new(),
            freeing_space: false,
            archived_delete_questions: BTreeSet::new(),
            diffs: crate::diff::Cache::new(),
            usage,
            updater,
            saved_programs: Vec::new(),
            saved_icons: BTreeMap::new(),
            saved_icon_stamps: BTreeMap::new(),
            keymap: kg_domain::Keymap::default(),
            keymap_error: None,
            plugins: None,
            #[cfg(any(test, feature = "test"))]
            program_environment: None,
            #[cfg(any(test, feature = "test"))]
            homes: BTreeMap::new(),
            tell_parent,
            ui: None,
            requests,
            refresh: crate::workspace::refresh::Refresh::default(),
            archived_purge_at: None,
            bus,
            preferences,
            snapshot_generation: 0,
            snapshot: std::sync::Mutex::new(None),
            #[cfg(any(test, feature = "test"))]
            holds: BTreeMap::new(),
            #[cfg(any(test, feature = "test"))]
            hold_reached: BTreeMap::new(),
            database_task: Some(database_task),
        };
        let workspace = WorkspaceHandle::open_state(workspace, operations);
        workspace.update(|workspace, _| prepare(workspace))?;
        spawn_background_tasks(&workspace, &runtime, incoming);
        on_ready(&workspace);
        workspace
            .spawn(|workspace| async move { resume(&workspace).await })
            .await?;
        Ok(workspace)
    })
}

fn spawn_background_tasks(
    workspace: &WorkspaceHandle,
    runtime: &Runtime,
    incoming: async_channel::Receiver<Envelope>,
) {
    let operations = &workspace.shared.operations;
    let weak = workspace.weak();
    operations
        .spawn(async move { serve_requests(weak, incoming).await })
        .detach();
    let weak = workspace.weak();
    let timer_runtime = runtime.clone();
    operations
        .spawn(async move { sweep_each_second(weak, &timer_runtime).await })
        .detach();
    let weak = workspace.weak();
    let timer_runtime = runtime.clone();
    operations
        .spawn(async move {
            loop {
                timer_runtime.timer(Duration::from_secs(1)).await;
                let Ok(handle) = weak.upgrade() else {
                    break;
                };
                if crate::automation::tick(&handle).await.is_none() {
                    break;
                }
            }
        })
        .detach();
}

async fn serve_requests(weak: WeakWorkspace, incoming: async_channel::Receiver<Envelope>) {
    while let Ok(envelope) = incoming.recv().await {
        let Ok(workspace) = weak.upgrade() else {
            break;
        };
        let (request, reply) = match envelope {
            Envelope::Request(request, reply) => (request, reply),
            Envelope::RemoveProject { id, threads, reply } => {
                crate::dispatch::spawn_remove_project(&workspace, id, threads, reply);
                continue;
            }
        };
        let result =
            crate::dispatch::contained(crate::dispatch::handle(&workspace, *request)).await;
        let _ = reply.send(result);
    }
}

async fn sweep_each_second(weak: WeakWorkspace, runtime: &Runtime) {
    loop {
        runtime.timer(Duration::from_secs(1)).await;
        let Ok(workspace) = weak.upgrade() else {
            break;
        };
        let Ok((transition, purge)) = workspace.read(|workspace, _| {
            let now = workspace.clock_now();
            let has_archived = workspace
                .threads
                .values()
                .any(|thread| thread.record.archived_at.is_some());
            (
                workspace.sweep_due(now),
                has_archived && workspace.archive_purge_due(now),
            )
        }) else {
            break;
        };
        if !transition && !purge {
            continue;
        }
        // The next sweep waits for this reply, so sweeps never pile up.
        if workspace.submit(Request::Sweep).await.is_err() {
            break;
        }
    }
}

// Picks up what the previous process left: interrupted removals, then programs it left running.
async fn resume(workspace: &WorkspaceHandle) -> Result<()> {
    workspace.refresh().await?;
    crate::environment::drop_expired_screens(workspace).await?;
    crate::settings::remember_keymap(workspace).await?;
    workspace.submit(Request::Leftovers).await?;
    crate::thread::queue::recover(workspace).await?;
    crate::lifecycle::recovery::resume_programs(workspace).await
}
