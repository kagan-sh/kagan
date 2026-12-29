use std::path::Path;

use super::kg_core::test_support::{self, TestAppContext};
use super::kg_core::{TestWorkspace, Workspace};

mod gpui {
    pub(crate) use super::test_support::{BackgroundExecutor, SendForegroundExecutor, Task};
}
use kg_domain::*;

pub(crate) type Result<T> = std::result::Result<T, OpError>;

pub(crate) struct Fixture {
    pub(crate) dir: tempfile::TempDir,
    pub(crate) project: ProjectId,
    pub(crate) workspace: TestWorkspace,
}

impl Fixture {
    pub(crate) async fn new(cx: &mut TestAppContext) -> Self {
        Self::seeded(cx, |_| {}).await
    }

    pub(crate) async fn seeded(
        cx: &mut TestAppContext,
        seed: impl FnOnce(&kg_store::Store),
    ) -> Self {
        Self::with_kind(cx, ProjectKind::Standard, seed).await
    }

    pub(crate) async fn with_kind(
        cx: &mut TestAppContext,
        kind: ProjectKind,
        seed: impl FnOnce(&kg_store::Store),
    ) -> Self {
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let project = ProjectId("project".into());
        let store = kg_store::Store::open(dir.path().join("kagan.sqlite3")).unwrap();
        seed(&store);
        store
            .put_project(&Project {
                id: project.clone(),
                kind,
                name: "Project".into(),
                path: dunce::canonicalize(dir.path()).unwrap(),
                git_remote_url: None,
                sort: 0,
                program: None,
            })
            .unwrap();
        drop(store);
        let workspace = open_at(&dir, cx, |_| {}).await.unwrap();
        Self {
            dir,
            project,
            workspace,
        }
    }

    /// Closes the app, lets `plant` edit the saved data, and opens it again.
    pub(crate) async fn restart(
        self,
        cx: &mut TestAppContext,
        plant: impl FnOnce(&mut kg_store::Store),
    ) -> Self {
        let Self {
            dir,
            project,
            workspace,
        } = self;
        super::kg_core::reset_test_workspace();
        drop(workspace);
        cx.run_until_parked();
        let mut store = kg_store::Store::open(dir.path().join("kagan.sqlite3")).unwrap();
        plant(&mut store);
        drop(store);
        let workspace = open_at(&dir, cx, |_| {}).await.unwrap();
        Self {
            dir,
            project,
            workspace,
        }
    }

    pub(crate) fn run_thread(&self, program: &str) -> Run {
        run_in(self.project.clone(), program)
    }

    pub(crate) fn run(&self, program: &str) -> Op {
        Op::Thread(ThreadOp::Run(Box::new(self.run_thread(program))))
    }
}

pub(crate) fn run_in(project: ProjectId, program: impl Into<String>) -> Run {
    Run {
        link: kg_domain::Link::Terminal,
        project_id: project,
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
    }
}

// Opens the app on `dir`, with every program's folder in it, before the restart's resume runs.
pub(crate) fn open_at(
    dir: &tempfile::TempDir,
    cx: &mut TestAppContext,
    prepare: impl FnOnce(&mut Workspace) + Send + 'static,
) -> super::kg_core::RuntimeTask<Result<super::kg_core::TestWorkspace>> {
    // A terminal's reader and exit threads wake the workspace from outside the test thread.
    cx.executor().allow_parking();
    let home = dir.path().to_path_buf();
    let runtime = super::kg_core::test_runtime!(
        gpui,
        cx.background_executor.clone(),
        cx.foreground_executor.to_send()
    );
    super::kg_core::open_test_workspace(
        dir.path().into(),
        std::env::current_exe().unwrap(),
        Some("/tmp/kagan-test.sock".into()),
        runtime,
        move |workspace| {
            super::kg_core::test_support::set_test_homes(workspace, &home);
            prepare(workspace);
        },
    )
}

pub(crate) fn program() -> &'static str {
    if cfg!(windows) { "cmd.exe" } else { "/bin/sh" }
}

pub(crate) async fn op(op: Op, cx: &mut TestAppContext) -> Result<OpResult> {
    cx.update(|cx| Workspace::dispatch(op, cx)).await
}

pub(crate) async fn op_value(operation: Op, cx: &mut TestAppContext) -> OpResult {
    op(operation, cx).await.unwrap()
}

pub(crate) async fn thread(id: &ThreadId, cx: &mut TestAppContext) -> Thread {
    let OpResult::Thread(thread) = op(Op::Thread(ThreadOp::Get { id: id.clone() }), cx)
        .await
        .unwrap()
    else {
        panic!("thread")
    };
    thread
}

pub(crate) fn git_in(path: &Path, args: &[&str]) {
    let output = std::process::Command::new("git")
        .arg("-C")
        .arg(path)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

pub(crate) async fn expect_thread(operation: Op, cx: &mut TestAppContext) -> Thread {
    let OpResult::Thread(thread) = op_value(operation, cx).await else {
        panic!("thread")
    };
    thread
}

pub(crate) struct Reap(pub(crate) u32);

impl Reap {
    pub(crate) fn of(id: &ThreadId, cx: &mut TestAppContext) -> Self {
        // An immediate exit can end before Run returns, leaving nothing to reap.
        Self(pid_of(id, cx).unwrap_or(0))
    }
}

impl Drop for Reap {
    fn drop(&mut self) {
        // `kill -9 -- -1` signals every process the user owns.
        if self.0 <= 1 {
            return;
        }
        #[cfg(unix)]
        {
            let _ = std::process::Command::new("kill")
                // Without `--`, Linux `kill -9 -7551` signalled group 7, not 7551.
                .args(["-9", "--", &format!("-{}", self.0)])
                .stderr(std::process::Stdio::null())
                .status();
            let _ = std::process::Command::new("kill")
                .args(["-9", &self.0.to_string()])
                .stderr(std::process::Stdio::null())
                .status();
        }
        #[cfg(windows)]
        {
            let _ = std::process::Command::new("taskkill")
                .args(["/F", "/T", "/PID", &self.0.to_string()])
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
        }
    }
}

pub(crate) async fn started(
    fixture: &Fixture,
    program: &str,
    cx: &mut TestAppContext,
) -> (ThreadId, Reap) {
    let OpResult::Thread(started) = op(fixture.run(program), cx).await.unwrap() else {
        panic!("thread")
    };
    let reap = Reap::of(&started.id, cx);
    (started.id, reap)
}

pub(crate) fn pid_of(id: &ThreadId, cx: &mut TestAppContext) -> Option<u32> {
    cx.update(|cx| Workspace::global(cx).read(cx).terminal_process_id(id))
}

#[cfg(unix)]
pub(crate) fn script(dir: &Path, name: &str, body: &str) -> String {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path.display().to_string()
}

pub(crate) async fn wait_for_status(id: &ThreadId, status: ThreadStatus, cx: &mut TestAppContext) {
    for _ in 0..400 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(50));
        cx.run_until_parked();
        if thread(id, cx).await.status == status {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let got = thread(id, cx).await.status;
    panic!("the thread never became {status:?} (it is {got:?})");
}
