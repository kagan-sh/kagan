use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::Duration;

use gpui::{App, AppContext, AsyncApp, Context, Entity, Global, Subscription, Task, WeakEntity};
use kg_domain::{OpError, ThreadId, prefs};
use tokio::sync::oneshot;

use super::recovery;
use crate::Workspace;
use crate::common::{closed, now};
use crate::host::database::{Database, Result};
use crate::runtime::{Runtime, RuntimeTask};
use crate::update::{InstallWhen, TICK, Updater};
use crate::workspace::{
    Envelope, News, Request, WorkspaceCx, WorkspaceGlobal, open_data, preview_mode,
};

fn tell_parent(
    workspace: &mut Workspace,
    id: &ThreadId,
    news: News<'_>,
    cx: &mut Context<Workspace>,
) {
    crate::thread::notify::tell_parent(workspace, id, news, &mut WorkspaceCx::new(cx));
}

impl Workspace {
    /// Opens the database and installs the workspace global. I/O runs in the background.
    ///
    /// # Errors
    /// Returns an error if the data folder or database cannot be opened.
    pub fn open(
        data_dir: PathBuf,
        cli: PathBuf,
        socket: Option<std::ffi::OsString>,
        cx: &mut App,
    ) -> Task<Result<Entity<Self>>> {
        Self::open_prepared(data_dir, cli, socket, |_| {}, cx)
    }
    // Like `open`, but `prepare` runs before the restart's resume, so a test sets up what resume reads.
    #[cfg(test)]
    pub(crate) fn open_with(
        data_dir: PathBuf,
        cli: PathBuf,
        socket: Option<std::ffi::OsString>,
        prepare: impl FnOnce(&mut Self) + 'static,
        cx: &mut App,
    ) -> Task<Result<Entity<Self>>> {
        Self::open_prepared(data_dir, cli, socket, prepare, cx)
    }
    fn open_prepared(
        data_dir: PathBuf,
        cli: PathBuf,
        socket: Option<std::ffi::OsString>,
        prepare: impl FnOnce(&mut Self) + 'static,
        cx: &mut App,
    ) -> Task<Result<Entity<Self>>> {
        let runtime = Runtime::gpui(cx.background_executor().clone());
        let opened = runtime.spawn_blocking(move || open_data(&data_dir));
        cx.spawn(async move |cx| {
            let (store, data_dir) = opened.await?;
            let (database, database_task) = Database::new(store, &runtime);
            database.call(recovery::interrupted).await?;
            let preview_setting = database.call(|store| store.setting(prefs::PREVIEW)).await?;
            let preview = preview_mode(preview_setting.as_ref());
            let workspace = cx.update(|cx| {
                crate::update::Updater::install(database.clone(), runtime.clone(), cx);
                let (requests, incoming) = async_channel::unbounded::<Envelope>();
                let workspace = cx.new(|cx: &mut Context<Self>| {
                    let retire_runtime = runtime.clone();
                    let automation_runtime = runtime.clone();
                    let usage = crate::usage::Cache::new(runtime.clone());
                    let requests_task =
                        cx.spawn(async move |this, cx| serve_requests(&this, incoming, cx).await);
                    let retire_task = cx.spawn(async move |this, cx| {
                        sweep_each_second(&this, &retire_runtime, cx).await;
                    });
                    Self {
                        pending: BTreeMap::new(),
                        clock: (now(), runtime.now()),
                        runtime,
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
                        tasks: BTreeMap::new(),
                        runs: BTreeMap::new(),
                        watching: false,
                        watch: crate::thread::Watch::new(),
                        removing: BTreeSet::new(),
                        freeing_space: false,
                        archived_delete_questions: BTreeSet::new(),
                        diffs: crate::diff::Cache::new(),
                        usage,
                        saved_programs: Vec::new(),
                        saved_icons: BTreeMap::new(),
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
                        bus: crate::bus::CoreEventBus::default(),
                        snapshot_generation: 0,
                        snapshot: std::sync::Mutex::new(None),
                        #[cfg(any(test, feature = "test"))]
                        holds: BTreeMap::new(),
                        #[cfg(any(test, feature = "test"))]
                        hold_reached: BTreeMap::new(),
                        _database_task: database_task,
                        _requests_task: requests_task,
                        _retire_task: retire_task,
                        _automation_task: cx.spawn(async move |this, cx| {
                            loop {
                                automation_runtime.timer(Duration::from_secs(1)).await;
                                let handle = crate::workspace::WorkspaceHandle::new(&this, cx);
                                if crate::automation::tick(&handle).await.is_none() {
                                    break;
                                }
                            }
                        }),
                        _bus: cx.subscribe_self(|workspace, event, _| workspace.mirror(event)),
                        _quit: cx.on_app_quit(|workspace, _| {
                            workspace.end_programs();
                            async {}
                        }),
                    }
                });
                workspace.update(cx, |workspace, _| prepare(workspace));
                cx.set_global(WorkspaceGlobal(workspace.clone()));
                workspace
            });
            resume(&workspace.downgrade(), cx).await?;
            Ok(workspace)
        })
    }
}

async fn serve_requests(
    this: &WeakEntity<Workspace>,
    incoming: async_channel::Receiver<Envelope>,
    cx: &mut AsyncApp,
) {
    while let Ok((request, reply)) = incoming.recv().await {
        let handle = crate::workspace::WorkspaceHandle::new(this, cx);
        let result = crate::dispatch::handle(&handle, request).await;
        // The caller dropped its task, so nobody reads the reply.
        let _ = reply.send(result);
    }
}

async fn sweep_each_second(this: &WeakEntity<Workspace>, runtime: &Runtime, cx: &mut AsyncApp) {
    loop {
        runtime.timer(Duration::from_secs(1)).await;
        let Some(workspace) = this.upgrade() else {
            break;
        };
        let task = workspace.update(cx, |workspace, _| {
            let (reply, receive) = oneshot::channel();
            // The next sweep waits for this reply, so sweeps never pile up.
            // A closed queue means the workspace is going.
            let _ = workspace.requests.try_send((Request::Sweep, reply));
            receive
        });
        if task.await.is_err() {
            break;
        }
    }
}

// Picks up what the previous process left: interrupted removals, then programs it left running.
async fn resume(this: &WeakEntity<Workspace>, cx: &mut AsyncApp) -> Result<()> {
    Workspace::refresh(this, cx).await?;
    let handle = crate::workspace::WorkspaceHandle::new(this, cx);
    crate::environment::drop_expired_screens(&handle).await?;
    crate::settings::remember_keymap(&handle).await?;
    let submitted = this
        .update(cx, |workspace, _| workspace.submit(Request::Leftovers))
        .map_err(closed)?;
    submitted.await?;
    crate::thread::queue::recover(&handle).await?;
    recovery::resume_programs(&handle).await
}

struct UpdaterGlobal {
    updater: Entity<Updater>,
    _quit: Subscription,
}
impl Global for UpdaterGlobal {}

impl Updater {
    pub(crate) fn install(database: Database, runtime: Runtime, cx: &mut App) {
        let updater = cx.new(|cx: &mut Context<Updater>| {
            let load_database = database.clone();
            let automatic_database = database.clone();
            let automatic_runtime = runtime.clone();
            let load = cx.spawn(async move |this, cx| {
                let saved = crate::update::saved(&load_database).await;
                _ = this.update(cx, |this, cx| {
                    this.apply_saved(saved);
                    cx.notify();
                });
            });
            let automatic = cx.spawn(async move |this, cx| {
                loop {
                    let on = crate::update::automatic_on(&automatic_database).await;
                    let now = automatic_runtime.now();
                    let checked =
                        this.update(cx, |this, cx| (on && this.due(now)).then(|| this.check(cx)));
                    match checked {
                        Ok(Some(task)) => drop(task.await),
                        Ok(None) => {}
                        Err(_) => return,
                    }
                    automatic_runtime.timer(TICK).await;
                }
            });
            Updater::new(
                database,
                runtime,
                RuntimeTask::from_gpui(load),
                RuntimeTask::from_gpui(automatic),
            )
        });
        let quit = cx.on_app_quit(|cx| {
            let updater = Updater::global(cx);
            updater.update(cx, |updater, _| updater.quit_work())
        });
        cx.set_global(UpdaterGlobal {
            updater,
            _quit: quit,
        });
    }

    #[must_use]
    pub fn global(cx: &App) -> Entity<Self> {
        cx.global::<UpdaterGlobal>().updater.clone()
    }

    pub fn check(&mut self, cx: &mut Context<Self>) -> Task<Result<()>> {
        let Some(work) = self.begin_check() else {
            return Task::ready(Ok(()));
        };
        cx.notify();
        cx.spawn(async move |this, cx| {
            let outcome = work.await;
            this.update(cx, |this, cx| {
                let result = this.finish_check(outcome);
                cx.notify();
                result
            })
            .map_err(|_| OpError::Failed("kagan is quitting".into()))?
        })
    }

    pub fn download(&mut self, when: InstallWhen, cx: &mut Context<Self>) -> Task<Result<()>> {
        match self.begin_download(when) {
            crate::update::DownloadStart::Changed => {
                cx.notify();
                Task::ready(Ok(()))
            }
            crate::update::DownloadStart::Error(error) => Task::ready(Err(error)),
            crate::update::DownloadStart::Started(work) => {
                cx.notify();
                cx.spawn(async move |this, cx| {
                    let done = work.finish().await;
                    this.update(cx, |this, cx| {
                        let result = done.apply(this);
                        cx.notify();
                        result
                    })
                    .map_err(|_| OpError::Failed("kagan is quitting".into()))?
                })
            }
        }
    }

    pub fn replace(&mut self, cx: &mut Context<Self>) -> Task<Result<()>> {
        let work = match self.begin_replace() {
            Ok(work) => work,
            Err(error) => return Task::ready(Err(error)),
        };
        cx.spawn(async move |this, cx| {
            let replaced = work.await;
            this.update(cx, |this, _| this.finish_replace(replaced))
                .map_err(|_| OpError::Failed("kagan is quitting".into()))?
        })
    }

    pub fn mark_whats_new_seen(&mut self, cx: &mut Context<Self>) {
        if self.mark_seen() {
            cx.notify();
        }
    }

    #[cfg(any(test, feature = "test"))]
    pub fn use_state(
        &mut self,
        state: kg_domain::UpdateState,
        target: crate::update::Target,
        cx: &mut Context<Self>,
    ) {
        self.set_for_test(state, target);
        cx.notify();
    }

    #[cfg(any(test, feature = "test"))]
    pub fn use_whats_new(
        &mut self,
        markdown: Option<String>,
        seen: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.set_whats_new(markdown, seen);
        cx.notify();
    }
}

impl Workspace {
    pub(crate) async fn refresh(this: &WeakEntity<Self>, cx: &mut AsyncApp) -> Result<()> {
        let handle = crate::workspace::WorkspaceHandle::new(this, cx);
        crate::workspace::reload::refresh(&handle).await
    }
}
