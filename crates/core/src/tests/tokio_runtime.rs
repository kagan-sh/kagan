use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kg_domain::{
    EnvironmentSpec, Link, Op, OpResult, Project, ProjectId, ProjectKind, Run, ThreadOp,
};

use crate::workspace::compat::{TestWorkspace, reset};
use crate::{Runtime, WorkspaceEvent, WorkspaceHandle};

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
    Op::Thread(ThreadOp::Run(Box::new(Run {
        link: Link::Terminal,
        project_id,
        program: program.into(),
        title: None,
        environment: EnvironmentSpec::ProjectDefault,
        visibility: None,
        parent_thread_id: None,
        quiet: false,
        lifecycle_owner_thread_id: None,
        options: Vec::new(),
        prompt: None,
        prompt_file: None,
        metadata: None,
    })))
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

    let OpResult::Thread(thread) = runtime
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
        let OpResult::Screen(screen) = runtime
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
    let task = handle.dispatch(run(project, "/bin/sh"));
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
