//! An owned process tree, and the Windows job object that ends it.

mod capture;
mod path;
mod process;

#[cfg(windows)]
mod job;

#[cfg(unix)]
mod tree;

#[cfg(test)]
mod tests;

pub use capture::{Captured, capture, capture_with_input};
pub use path::{find_program, pathext, user_path, warm_user_path};
pub use process::Process;

pub const UNSET_ENV: [&str; 3] = ["KG_ENVIRONMENT_ID", "KG_DATA_DIR", "KG_NO_START"];

#[cfg(windows)]
pub use job::Job;
#[cfg(unix)]
pub use tree::{kill_leader, kill_tree, pid_of};

/// Locks the mutex.
///
/// # Panics
/// When a panicking holder poisoned the mutex.
#[expect(clippy::expect_used, reason = "poisoned mutex indicates a prior panic")]
pub fn lock<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .expect("a shared lock was poisoned by a panicking holder")
}

pub mod log {
    use std::fmt;
    use std::io::Write as _;

    pub fn error(args: fmt::Arguments<'_>) {
        let _ = writeln!(std::io::stderr(), "kg: {args}");
    }
}
