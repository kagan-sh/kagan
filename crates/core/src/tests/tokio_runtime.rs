use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[cfg(unix)]
use kg_domain::{Environment, EnvironmentId, EnvironmentProvider, EnvironmentStatus, Timestamp};
use kg_domain::{
    Op, OpError, OpResult, Project, ProjectId, ProjectKind, SurfaceOp, ThemeOp, ThreadOp,
};

use crate::workspace::Hold;
#[cfg(unix)]
use crate::workspace::Request;
use crate::workspace::test_support::{TestWorkspace, reset};
use crate::{Runtime, UiDispatch, WorkspaceEvent, WorkspaceHandle};

fn seed_project(dir: &Path) -> ProjectId {
    let id = ProjectId("project".into());
    let store = kg_store::Store::open(dir.join("kagan.sqlite3")).expect("store opens");
    store
        .put_project(&Project {
            id: id.clone(),
            kind: ProjectKind::Standard,
            name: "Project".into(),
            path: dunce::canonicalize(dir).expect("folder resolves"),
            git_remote_url: None,
            sort: 0,
            program: None,
        })
        .expect("project stores");
    id
}

fn open(runtime: &tokio::runtime::Runtime, dir: &Path) -> Open {
    let workspace_runtime = Runtime::tokio(runtime.handle().clone());
    let workspace = runtime.block_on(async move {
        crate::open_test_workspace(
            dir.to_path_buf(),
            std::env::current_exe().expect("test executable"),
            None,
            workspace_runtime,
            |_| {},
        )
        .await
        .expect("workspace opens")
    });
    Open(workspace)
}

fn run(project_id: ProjectId, program: &str) -> Op {
    Op::Thread(ThreadOp::Run(Box::new(super::run_in(project_id, program))))
}

fn threads() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("tokio runtime builds")
}

fn self_program() -> String {
    format!(
        "\"{}\" --help",
        std::env::current_exe().expect("test executable").display()
    )
}

struct Open(TestWorkspace);

impl Open {
    fn handle(&self) -> WorkspaceHandle {
        self.0.handle()
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        self.0.handle().end_programs();
        reset();
    }
}

#[cfg(unix)]
fn script(dir: &Path, name: &str, body: &str) -> String {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join(name);
    std::fs::write(&path, body).expect("script writes");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("script runs");
    path.display().to_string()
}

async fn wait_for(mut ready: impl FnMut() -> bool, what: &str) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if ready() {
            return;
        }
        assert!(Instant::now() < deadline, "{what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[cfg(unix)]
fn seed_reused_worktree(dir: &Path) -> (ProjectId, EnvironmentId, std::path::PathBuf) {
    let repo = dir.join("repo");
    std::fs::create_dir_all(&repo).expect("repo folder creates");
    super::empty_repo(&repo);
    let folder = dir.join("reused");
    std::fs::create_dir_all(&folder).expect("reused folder creates");
    let project = ProjectId("project".into());
    let environment = EnvironmentId("env_reused".into());
    let store = kg_store::Store::open(dir.join("kagan.sqlite3")).expect("store opens");
    store
        .put_project(&Project {
            id: project.clone(),
            kind: ProjectKind::Standard,
            name: "Project".into(),
            path: repo,
            git_remote_url: None,
            sort: 0,
            program: None,
        })
        .expect("project stores");
    store
        .put_environment(&Environment {
            id: environment.clone(),
            project_id: project.clone(),
            path: folder.clone(),
            status: EnvironmentStatus::Ready,
            provider: EnvironmentProvider::Worktree,
            branch: None,
            base_branch: None,
            retire_at: Some(Timestamp(0)),
            error: None,
        })
        .expect("environment stores");
    (project, environment, folder)
}

#[test]
fn tokio_run_answers_with_its_thread_when_refresh_skips_stale_load() {
    let runtime = threads();
    let dir = tempfile::tempdir().expect("temp dir");
    let project = seed_project(dir.path());
    let workspace = open(&runtime, dir.path());
    let handle = workspace.handle();
    let (run_release, run_held) = async_channel::bounded(1);
    let (run_reached, run_entered) = async_channel::bounded(1);
    handle
        .update(|workspace, _| {
            workspace.holds.insert(Hold::Run, run_held);
            workspace.hold_reached.insert(Hold::Run, run_reached);
        })
        .expect("holds install");
    let running = handle.dispatch(run(project, &self_program()));
    runtime.block_on(wait_for(
        || run_entered.try_recv().is_ok(),
        "the run reaches its hold",
    ));
    let (refresh_release, refresh_held) = async_channel::bounded(2);
    let (refresh_reached, refresh_entered) = async_channel::bounded(2);
    handle
        .update(|workspace, _| {
            workspace.holds.insert(Hold::Refresh, refresh_held);
            workspace
                .hold_reached
                .insert(Hold::Refresh, refresh_reached);
        })
        .expect("refresh hold installs");
    let _ = run_release.try_send(());
    for _ in 0..2 {
        runtime.block_on(wait_for(
            || refresh_entered.try_recv().is_ok(),
            "the run's refresh reaches its hold",
        ));
        handle
            .update(|workspace, _| workspace.touch())
            .expect("touch");
        let _ = refresh_release.try_send(());
    }
    let _ = refresh_release.try_send(());
    let outcome = runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(10), running)
            .await
            .expect("the run answers")
    });
    let OpResult::Thread(thread) = outcome.expect("the run keeps its thread") else {
        panic!("thread");
    };
    let seen = runtime.block_on(async {
        tokio::time::timeout(
            Duration::from_secs(5),
            handle.dispatch(Op::Thread(ThreadOp::Get {
                id: thread.id.clone(),
            })),
        )
        .await
        .expect("the next operation answers")
    });
    assert!(matches!(seen, Ok(OpResult::Thread(_))), "{seen:?}");
}

#[cfg(unix)]
#[test]
fn adding_a_project_runs_git_off_the_sqlite_worker() {
    let runtime = threads();
    let dir = tempfile::tempdir().expect("temp dir");
    seed_project(dir.path());
    let workspace = open(&runtime, dir.path());
    let handle = workspace.handle();
    let folder = dir.path().join("new-project");
    std::fs::create_dir_all(&folder).expect("project folder creates");
    let folder = dunce::canonicalize(&folder).expect("folder resolves");
    let entered = dir.path().join("git-entered");
    let git = script(
        dir.path(),
        "slow-git",
        &format!(
            "#!/bin/sh\ntouch '{}'\nsleep 1\nexit 0\n",
            entered.display()
        ),
    );
    crate::host::git::set_program(&folder, "git", Some(git.into()));
    let adding = handle.dispatch(Op::Project(kg_domain::ProjectOp::Add {
        path: folder.clone(),
    }));
    runtime.block_on(wait_for(
        || entered.exists(),
        "the project's git command starts",
    ));
    let listed = runtime.block_on(async {
        tokio::time::timeout(
            Duration::from_millis(400),
            handle.dispatch(Op::Project(kg_domain::ProjectOp::List)),
        )
        .await
    });
    crate::host::git::set_program(&folder, "git", None);
    assert!(
        matches!(listed, Ok(Ok(OpResult::Projects(_)))),
        "the SQLite worker stayed busy while git ran: {listed:?}"
    );
    let added = runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(5), adding)
            .await
            .expect("the project add finishes")
    });
    assert!(matches!(added, Ok(OpResult::Project(_))), "{added:?}");
}

#[cfg(unix)]
#[test]
fn tokio_dispatch_keeps_typed_key_order() {
    use std::os::unix::fs::PermissionsExt;

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("tokio runtime builds");
    let dir = tempfile::tempdir().expect("temp dir");
    let project = seed_project(dir.path());
    let workspace = open(&runtime, dir.path());
    let handle = workspace.handle();

    let program = dir.path().join("echoer");
    std::fs::write(&program, "#!/bin/sh\nexec cat\n").expect("script writes");
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755))
        .expect("script runs");

    let kg_domain::OpResult::Thread(thread) = runtime
        .block_on(handle.dispatch(run(project, &program.display().to_string())))
        .expect("run dispatches")
    else {
        panic!("thread");
    };
    let id = thread.id;

    // Every key is dispatched before the earlier one answers, as typing in the window does.
    let tasks: Vec<_> = "abcdefghijklmnopqrstuvwxyz"
        .chars()
        .map(|ch| {
            handle.dispatch(Op::Thread(ThreadOp::Input {
                id: id.clone(),
                text: ch.to_string(),
                terminal: None,
                attachments: Vec::new(),
            }))
        })
        .collect();
    runtime.block_on(async {
        for task in tasks {
            task.await.expect("input dispatch");
        }
    });

    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let kg_domain::OpResult::Screen(screen) = runtime
            .block_on(handle.dispatch(Op::Thread(ThreadOp::Screen {
                id: id.clone(),
                scrollback: false,
                lines: None,
                terminal: None,
            })))
            .expect("screen dispatches")
        else {
            panic!("screen");
        };
        if screen.contains("abcdefghijklmnopqrstuvwxyz") {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "typed keys arrived out of order:\n{screen}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    runtime
        .block_on(handle.dispatch(Op::Thread(ThreadOp::Input {
            id,
            text: "\u{4}".into(),
            terminal: None,
            attachments: Vec::new(),
        })))
        .expect("eof dispatches");
}

#[test]
fn tokio_dropping_dispatch_task_keeps_accepted_work() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime builds");
    let dir = tempfile::tempdir().expect("temp dir");
    let project = seed_project(dir.path());
    let workspace = open(&runtime, dir.path());
    let handle = workspace.handle();
    let task = handle.dispatch(run(project, &self_program()));
    drop(task);

    let deadline = Instant::now() + Duration::from_secs(5);
    let kept = runtime.block_on(async {
        loop {
            let (reserved, threads) = handle
                .read(|workspace, _| {
                    (
                        !workspace.preparing_projects.is_empty(),
                        workspace.threads.len(),
                    )
                })
                .expect("workspace reads");
            if !reserved && threads > 0 {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    });
    assert!(
        kept,
        "dropping the caller cancelled an accepted run or left its project reserved"
    );
}

#[test]
fn tokio_events_leave_in_the_order_updates_queued_them() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("tokio runtime builds");
    let dir = tempfile::tempdir().expect("temp dir");
    seed_project(dir.path());
    let workspace = open(&runtime, dir.path());
    let handle = workspace.handle();

    let seen = Arc::new(Mutex::new(Vec::new()));
    let heard = seen.clone();
    let _subscription = handle.subscribe(move |event| {
        if let WorkspaceEvent::AutomationPaused(_, reason) = event
            && let Ok(number) = reason.parse::<usize>()
        {
            heard.lock().expect("order list").push(number);
        }
    });
    let next = Arc::new(AtomicUsize::new(0));
    let threads: Vec<_> = (0..3)
        .map(|_| {
            let handle = handle.clone();
            let next = next.clone();
            std::thread::spawn(move || {
                for _ in 0..2000 {
                    handle
                        .update(|_, cx| {
                            let number = next.fetch_add(1, Ordering::SeqCst);
                            cx.emit(WorkspaceEvent::AutomationPaused(
                                String::new(),
                                number.to_string(),
                            ));
                        })
                        .expect("workspace updates");
                }
            })
        })
        .collect();
    for thread in threads {
        thread.join().expect("update thread joins");
    }
    let seen = seen.lock().expect("order list").clone();
    let expected: Vec<usize> = (0..6000).collect();
    assert_eq!(seen, expected, "events left the workspace out of order");
}

#[cfg(unix)]
#[test]
fn tokio_slow_operation_does_not_block_typing_in_another_thread() {
    let runtime = threads();
    let dir = tempfile::tempdir().expect("temp dir");
    let project = seed_project(dir.path());
    let workspace = open(&runtime, dir.path());
    let handle = workspace.handle();

    let echoer = script(dir.path(), "echoer", "#!/bin/sh\nexec cat\n");
    let exit = script(dir.path(), "exit", "#!/bin/sh\nexit 7\n");
    let OpResult::Thread(first) = runtime
        .block_on(handle.dispatch(run(project.clone(), &exit)))
        .expect("first run dispatches")
    else {
        panic!("thread");
    };
    let OpResult::Thread(second) = runtime
        .block_on(handle.dispatch(run(project, &echoer)))
        .expect("second run dispatches")
    else {
        panic!("thread");
    };
    runtime.block_on(wait_for(
        || {
            handle
                .read(|workspace, _| {
                    workspace
                        .threads
                        .get(&first.id)
                        .is_some_and(|thread| !thread.record.status.running())
                })
                .expect("workspace reads")
        },
        "the first program never ended",
    ));

    let (release, held) = async_channel::bounded(1);
    let (reached, entered) = async_channel::bounded(1);
    handle
        .update(|workspace, _| {
            workspace.holds.insert(Hold::Start, held);
            workspace.hold_reached.insert(Hold::Start, reached);
        })
        .expect("holds install");
    let slow = handle.dispatch(Op::Thread(ThreadOp::StartAgain {
        id: first.id.clone(),
    }));
    runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(5), entered.recv())
            .await
            .expect("the slow operation reaches its hold")
            .expect("hold signal");
    });

    let typed = handle.dispatch(Op::Thread(ThreadOp::Input {
        id: second.id.clone(),
        text: "typed-while-held".into(),
        terminal: None,
        attachments: Vec::new(),
    }));
    runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(5), typed)
            .await
            .expect("typing waited behind another thread's slow operation")
            .expect("input dispatches");
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let kg_domain::OpResult::Screen(screen) = handle
                .dispatch(Op::Thread(ThreadOp::Screen {
                    id: second.id.clone(),
                    scrollback: false,
                    lines: None,
                    terminal: None,
                }))
                .await
                .expect("screen dispatches")
            else {
                panic!("screen");
            };
            if screen.contains("typed-while-held") {
                break;
            }
            assert!(Instant::now() < deadline, "the typed text never arrived");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    });
    let _ = release.try_send(());
    runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(5), slow)
            .await
            .expect("the slow operation finishes")
            .expect("start again dispatches");
    });
    let _ = runtime.block_on(handle.dispatch(Op::Thread(ThreadOp::Input {
        id: second.id,
        text: "\u{4}".into(),
        terminal: None,
        attachments: Vec::new(),
    })));
}

#[test]
fn tokio_panicking_operation_answers_with_error_and_keeps_working() {
    let runtime = threads();
    let dir = tempfile::tempdir().expect("temp dir");
    seed_project(dir.path());
    let workspace = open(&runtime, dir.path());
    let handle = workspace.handle();
    let driver: UiDispatch = Arc::new(|_| Box::pin(async { panic!("test operation panic") }));
    handle
        .update(|workspace, _| workspace.set_ui_driver(driver))
        .expect("driver installs");

    let new_theme = runtime.block_on(async {
        tokio::time::timeout(
            Duration::from_secs(5),
            handle.dispatch(Op::Theme(ThemeOp::New {
                id: "boom".into(),
                from: None,
            })),
        )
        .await
        .expect("the panicking operation answers")
    });
    assert!(
        matches!(new_theme, Err(OpError::Failed(_))),
        "{new_theme:?}"
    );

    let surface = runtime.block_on(async {
        tokio::time::timeout(
            Duration::from_secs(5),
            handle.dispatch(Op::Surface(SurfaceOp::Threads)),
        )
        .await
        .expect("the serialized panicking operation answers")
    });
    assert!(matches!(surface, Err(OpError::Failed(_))), "{surface:?}");

    let sidebar = runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(5), handle.dispatch(Op::Sidebar))
            .await
            .expect("the executor answers after a panic")
    });
    assert!(matches!(sidebar, Ok(OpResult::Sidebar(_))), "{sidebar:?}");

    let preference = runtime.block_on(async {
        tokio::time::timeout(
            Duration::from_secs(5),
            handle.dispatch(Op::Preference(kg_domain::PreferenceOp::Set {
                key: kg_domain::prefs::CONFIRM_ARCHIVE.into(),
                value: serde_json::json!(true),
            })),
        )
        .await
        .expect("the loop answers after a panic")
    });
    assert!(
        matches!(preference, Ok(OpResult::Setting(_))),
        "{preference:?}"
    );
}

#[cfg(unix)]
#[test]
fn tokio_cleanup_waits_for_a_run_reusing_a_worktree() {
    let runtime = threads();
    let dir = tempfile::tempdir().expect("temp dir");
    let (project, environment, folder) = seed_reused_worktree(dir.path());
    let data_dir = dir.path().to_path_buf();
    let workspace_runtime = Runtime::tokio(runtime.handle().clone());
    let workspace = runtime.block_on(async move {
        crate::open_test_workspace(
            data_dir,
            std::env::current_exe().expect("test executable"),
            None,
            workspace_runtime,
            |_| {},
        )
        .await
        .expect("workspace opens")
    });
    let workspace = Open(workspace);
    let handle = workspace.handle();

    let (release, held) = async_channel::bounded(1);
    let (reached, entered) = async_channel::bounded(1);
    handle
        .update(|workspace, _| {
            workspace.holds.insert(Hold::Run, held);
            workspace.hold_reached.insert(Hold::Run, reached);
        })
        .expect("holds install");
    let mut insert = super::run_in(project, super::program());
    insert.environment = kg_domain::EnvironmentSpec::Reuse {
        environment_id: environment.clone(),
    };
    insert.title = Some("reused".into());
    let running = handle.dispatch(Op::Thread(ThreadOp::Run(Box::new(insert))));
    runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(10), entered.recv())
            .await
            .expect("the run reaches its hold")
            .expect("hold signal");
    });

    let sweep = handle.submit(Request::Sweep);
    let destroyed = runtime.block_on(async {
        tokio::time::timeout(Duration::from_millis(500), async {
            loop {
                let status = handle
                    .read(|workspace, _| {
                        workspace
                            .environments
                            .get(&environment)
                            .map(|environment| environment.record().status)
                    })
                    .expect("workspace reads");
                if status == Some(EnvironmentStatus::Destroyed) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .is_ok()
    });
    let _ = release.try_send(());
    let outcome = runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(10), running)
            .await
            .expect("the run finishes")
    });
    let sweep = runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(10), sweep)
            .await
            .expect("the sweep replies")
    });
    assert!(
        !destroyed,
        "the sweep destroyed the worktree while the run was waiting"
    );
    assert!(outcome.is_ok(), "the run was refused: {outcome:?}");
    assert!(sweep.is_ok(), "the sweep failed: {sweep:?}");
    assert!(folder.exists(), "the reused worktree was removed");
}

struct Log {
    _subscription: crate::EventSubscription,
    seen: Arc<Mutex<Vec<u64>>>,
    thread: kg_domain::ThreadId,
    workspace: Open,
    _dir: tempfile::TempDir,
    runtime: tokio::runtime::Runtime,
}

impl Log {
    fn open() -> Self {
        let runtime = threads();
        let dir = tempfile::tempdir().expect("temp dir");
        let project = seed_project(dir.path());
        let workspace = open(&runtime, dir.path());
        let handle = workspace.handle();
        let OpResult::Thread(thread) = runtime
            .block_on(handle.dispatch(run(project, &self_program())))
            .expect("run dispatches")
        else {
            panic!("thread");
        };
        let seen = Arc::new(Mutex::new(Vec::new()));
        let heard = seen.clone();
        let subscription = handle.subscribe(move |event| {
            if let WorkspaceEvent::Event { event, .. } = event {
                heard.lock().expect("order list").push(event.seq);
            }
        });
        Self {
            _subscription: subscription,
            seen,
            thread: thread.id,
            workspace,
            _dir: dir,
            runtime,
        }
    }

    fn write(&self) -> crate::RuntimeTask<()> {
        let id = self.thread.clone();
        self.workspace.handle().spawn(move |handle| async move {
            handle
                .events(id, vec![kg_domain::EventKind::TurnStarted])
                .await
                .expect("event is written");
        })
    }

    fn send(&self, op: ThreadOp) -> crate::RuntimeTask<()> {
        let sent = self.workspace.handle().dispatch(Op::Thread(op));
        self.workspace.handle().spawn(|_| async move {
            sent.await.expect("op is done");
        })
    }

    fn keeps_order_when_second(&self, second: impl FnOnce(&Self) -> crate::RuntimeTask<()>) {
        let (runtime, handle, seen) = (&self.runtime, self.workspace.handle(), &self.seen);
        let before = seen.lock().expect("order list").len();
        let (release, held) = async_channel::bounded(1);
        let (reached, saved) = async_channel::bounded(1);
        handle
            .update(|workspace, _| {
                workspace.holds.insert(Hold::EventSaved, held);
                workspace.hold_reached.insert(Hold::EventSaved, reached);
            })
            .expect("hold is set");
        let first = self.write();
        runtime.block_on(saved.recv()).expect("first is saved");
        handle
            .update(|workspace, _| {
                workspace.holds.remove(&Hold::EventSaved);
                workspace.hold_reached.remove(&Hold::EventSaved);
            })
            .expect("hold is cleared");
        let mut second = second(self);
        let _ = runtime.block_on(async {
            tokio::time::timeout(Duration::from_millis(200), &mut second).await
        });
        drop(release);
        runtime.block_on(first);
        let announced = Instant::now() + Duration::from_secs(10);
        while seen.lock().expect("order list").len() < before + 2 {
            assert!(Instant::now() < announced, "both events are announced");
            std::thread::sleep(Duration::from_millis(5));
        }
        let seen = seen.lock().expect("order list");
        assert!(seen.is_sorted(), "announced out of log order: {seen:?}");
    }
}

#[test]
fn tokio_many_writers_to_one_thread_keep_its_log_order() {
    const WRITERS: usize = 8;
    const EACH: usize = 500;
    let log = Log::open();
    let (runtime, handle, seen) = (&log.runtime, log.workspace.handle(), &log.seen);
    let writers: Vec<_> = (0..WRITERS)
        .map(|_| {
            let id = log.thread.clone();
            handle.spawn(move |handle| async move {
                for _ in 0..EACH {
                    handle
                        .events(id.clone(), vec![kg_domain::EventKind::TurnStarted])
                        .await
                        .expect("event is written");
                }
            })
        })
        .collect();
    for writer in writers {
        runtime.block_on(writer);
    }
    let seen = seen.lock().expect("order list");
    assert!(seen.len() >= WRITERS * EACH);
    let late = seen.windows(2).filter(|pair| pair[1] < pair[0]).count();
    assert_eq!(late, 0, "events reached the window out of log order");
}

#[test]
fn tokio_an_event_saved_second_is_not_announced_first() {
    Log::open().keeps_order_when_second(Log::write);
}

#[test]
fn tokio_an_archive_and_its_undo_wait_for_an_earlier_event() {
    let log = Log::open();
    let id = log.thread.clone();
    log.keeps_order_when_second(|log| log.send(ThreadOp::Archive { id: id.clone() }));
    log.keeps_order_when_second(|log| log.send(ThreadOp::Unarchive { id: id.clone() }));
}

#[test]
fn tokio_work_on_the_workspace_stays_on_one_thread() {
    let runtime = threads();
    let dir = tempfile::tempdir().expect("temp dir");
    let workspace = open(&runtime, dir.path());
    let handle = workspace.handle();
    let (sent, names) = async_channel::unbounded();
    let report = move |sent: async_channel::Sender<Option<String>>| async move {
        for _ in 0..3 {
            let name = std::thread::current().name().map(str::to_owned);
            sent.send(name).await.expect("name is heard");
            tokio::task::yield_now().await;
        }
    };
    let (from_handle, from_update) = (sent.clone(), sent);
    let first = handle.spawn(move |_| report(from_handle));
    handle
        .update(|_, cx| cx.spawn(move |_| report(from_update)))
        .expect("workspace updates");
    runtime.block_on(first);
    for _ in 0..6 {
        let name = runtime.block_on(names.recv()).expect("work runs");
        assert_eq!(name.as_deref(), Some("kg-operations"));
    }
}
