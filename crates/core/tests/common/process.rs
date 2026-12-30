#[cfg(unix)]
use std::path::Path;

use super::common::{Fixture, op};
use super::kg_core::Workspace;
use super::kg_core::test_support::TestAppContext;
use kg_domain::*;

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
