#![expect(
    clippy::disallowed_types,
    reason = "temporary W0-B allowlist: std::process::Command call sites are cleaned up in W1 and W2"
)]
#![cfg_attr(
    unix,
    expect(clippy::unwrap_used, reason = "a test stops at the first broken step")
)]
use std::ops::{Deref, DerefMut};
use std::path::Path;
use std::process::{Child, Command};

pub(crate) struct ChildGuard(pub(crate) Child);

impl ChildGuard {
    pub(crate) fn new(child: Child) -> Self {
        Self(child)
    }

    pub(crate) fn terminate(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Deref for ChildGuard {
    type Target = Child;

    fn deref(&self) -> &Child {
        &self.0
    }
}

impl DerefMut for ChildGuard {
    fn deref_mut(&mut self) -> &mut Child {
        &mut self.0
    }
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        self.terminate();
    }
}

pub(crate) fn kg_bin() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_kg"));
    command
        .env_remove("KG_CLI")
        .env_remove("KG_THREAD_ID")
        .env_remove("KG_PROJECT_ID")
        .env_remove("KG_ENVIRONMENT_ID");
    command
}

pub(crate) fn private_dir(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    #[cfg(not(unix))]
    let _ = path;
}
