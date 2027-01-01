use crate::git;
use crate::runner::wrapper_active;
use std::env;
use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::Duration;

const SLOTS_DIR_NAME: &str = "kagan-build-slots";
const POLL_INTERVAL: Duration = Duration::from_millis(100);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SlotPool {
    Heavy,
    Light,
    Mutants,
}

impl SlotPool {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Heavy => "heavy",
            Self::Light => "light",
            Self::Mutants => "mutants",
        }
    }

    pub(crate) fn capacity(self) -> usize {
        match self {
            Self::Heavy | Self::Mutants => 1,
            Self::Light => 3,
        }
    }
}

#[derive(Debug)]
pub(crate) struct SlotGuard(File);

impl Drop for SlotGuard {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

pub(crate) fn classify<T: AsRef<str>>(cargo_args: &[T]) -> SlotPool {
    let mut workspace = false;
    let mut llvm_cov = false;
    let mut tests = false;
    let mut clippy = false;
    let mut package = false;
    let mut mutants = false;
    for raw in cargo_args {
        let arg = raw.as_ref();
        match arg {
            "mutants" => mutants = true,
            "--workspace" => workspace = true,
            "llvm-cov" => llvm_cov = true,
            "test" | "nextest" | "t" => tests = true,
            "clippy" => clippy = true,
            "-p" | "--package" => package = true,
            _ if is_package_arg(arg) => package = true,
            _ => {}
        }
    }
    if mutants {
        SlotPool::Mutants
    } else if workspace || llvm_cov || ((tests || clippy) && !package) {
        SlotPool::Heavy
    } else {
        SlotPool::Light
    }
}

fn is_package_arg(arg: &str) -> bool {
    arg.starts_with("--package=")
        || (arg.starts_with("-p") && !arg.starts_with("--") && arg.len() > 2)
}

pub(crate) fn should_lock(
    no_slot: bool,
    ci_env: Option<&OsStr>,
    wrapper_env: Option<&OsStr>,
) -> bool {
    !no_slot && ci_env.is_none_or(OsStr::is_empty) && !wrapper_active(wrapper_env)
}

pub(crate) fn slots_dir(repo_root: &Path) -> Result<PathBuf, String> {
    Ok(git::git_common_dir(repo_root)?.join(SLOTS_DIR_NAME))
}

fn slot_path(slots_dir: &Path, pool: SlotPool, index: usize) -> PathBuf {
    slots_dir.join(format!("{}-{index}.lock", pool.as_str()))
}

pub(crate) fn try_acquire(slots_dir: &Path, pool: SlotPool) -> Result<Option<SlotGuard>, String> {
    fs::create_dir_all(slots_dir).map_err(|err| {
        format!(
            "cannot create build slot directory {}: {err}",
            slots_dir.display()
        )
    })?;
    for index in 1..=pool.capacity() {
        let path = slot_path(slots_dir, pool, index);
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .map_err(|err| format!("cannot open build slot {}: {err}", path.display()))?;
        match file.try_lock() {
            Ok(()) => return Ok(Some(SlotGuard(file))),
            Err(TryLockError::WouldBlock) => {}
            Err(TryLockError::Error(err)) => {
                return Err(format!("cannot lock build slot {}: {err}", path.display()));
            }
        }
    }
    Ok(None)
}

pub(crate) fn acquire(
    slots_dir: &Path,
    pool: SlotPool,
    mut on_wait: impl FnMut(),
) -> Result<SlotGuard, String> {
    let mut announced = false;
    loop {
        if let Some(guard) = try_acquire(slots_dir, pool)? {
            return Ok(guard);
        }
        if !announced {
            on_wait();
            announced = true;
        }
        thread::sleep(POLL_INTERVAL);
    }
}

pub(crate) fn run_slot(cargo_args: &[String], err: &mut impl Write) -> Result<i32, String> {
    if cargo_args.is_empty() {
        return Err("slot requires cargo arguments".to_string());
    }
    let cwd = env::current_dir().map_err(|err| format!("cannot determine cwd: {err}"))?;
    let lock = if should_lock(
        false,
        env::var_os("CI").as_deref(),
        env::var_os("KAGAN_CARGO_WRAPPER").as_deref(),
    ) {
        let root = git::repo_root(&cwd)?;
        Some((slots_dir(&root)?, classify(cargo_args)))
    } else {
        None
    };
    let _guard = match lock {
        Some((dir, pool)) => Some(acquire(&dir, pool, || {
            let _ = writeln!(err, "build-slot: waiting for {} slot", pool.as_str());
        })?),
        None => None,
    };
    let mut command = Command::new("cargo");
    command.args(cargo_args);
    for key in git::GIT_HOOK_ENV {
        command.env_remove(key);
    }
    let status = command
        .status()
        .map_err(|err| format!("failed to run cargo: {err}"))?;
    Ok(status.code().unwrap_or(1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use tempfile::TempDir;

    #[test]
    fn classifies_heavy_light_and_mutants_pools() {
        for args in [
            &["clippy", "--all-targets", "--workspace"][..],
            &["t", "--workspace"][..],
            &["clippy"][..],
            &["t"][..],
            &["test"][..],
            &["nextest"][..],
            &["llvm-cov"][..],
            &["clippy", "-p", "kg-ui", "--workspace"][..],
        ] {
            assert_eq!(classify(args), SlotPool::Heavy, "{args:?}");
        }
        for args in [
            &["clippy", "-p", "kg-ui"][..],
            &["t", "--package", "kg-core"][..],
            &["nextest", "--package=kg-core"][..],
            &["test", "-pkg-core"][..],
            &["check", "-p", "kg-core"][..],
            &["fmt"][..],
            &["metadata"][..],
        ] {
            assert_eq!(classify(args), SlotPool::Light, "{args:?}");
        }
        let empty: &[&str] = &[];
        assert_eq!(classify(empty), SlotPool::Light);
        assert_eq!(classify(&["mutants"]), SlotPool::Mutants);
        assert_eq!(classify(&["mutants", "--workspace"]), SlotPool::Mutants);
    }

    #[test]
    fn exposes_pool_names_and_capacities() {
        assert_eq!(SlotPool::Heavy.as_str(), "heavy");
        assert_eq!(SlotPool::Light.as_str(), "light");
        assert_eq!(SlotPool::Mutants.as_str(), "mutants");
        assert_eq!(SlotPool::Heavy.capacity(), 1);
        assert_eq!(SlotPool::Light.capacity(), 3);
        assert_eq!(SlotPool::Mutants.capacity(), 1);
    }

    #[test]
    fn skips_locking_when_ci_no_slot_or_wrapper_is_set() {
        assert!(should_lock(false, None, None));
        assert!(should_lock(false, Some(OsStr::new("")), None));
        assert!(!should_lock(false, Some(OsStr::new("1")), None));
        assert!(!should_lock(false, Some(OsStr::new("true")), None));
        assert!(!should_lock(true, None, None));
        assert!(!should_lock(
            false,
            None,
            Some(OsStr::new("~/bin/cargo-wrapper"))
        ));
        assert!(should_lock(false, None, Some(OsStr::new("   "))));
        assert!(!should_lock(
            true,
            Some(OsStr::new("1")),
            Some(OsStr::new("wrapper"))
        ));
    }

    #[test]
    fn enforces_pool_capacity_and_releases_on_drop() {
        let dir = TempDir::new().unwrap();
        let slots = dir.path().join("kagan-build-slots");

        let heavy = try_acquire(&slots, SlotPool::Heavy).unwrap().unwrap();
        assert!(slots.join("heavy-1.lock").is_file());
        assert!(try_acquire(&slots, SlotPool::Heavy).unwrap().is_none());

        let light: Vec<_> = (0..3)
            .map(|_| try_acquire(&slots, SlotPool::Light).unwrap().unwrap())
            .collect();
        assert!(slots.join("light-3.lock").is_file());
        assert!(try_acquire(&slots, SlotPool::Light).unwrap().is_none());

        let mutants = try_acquire(&slots, SlotPool::Mutants).unwrap().unwrap();
        assert!(try_acquire(&slots, SlotPool::Mutants).unwrap().is_none());

        drop(heavy);
        assert!(try_acquire(&slots, SlotPool::Heavy).unwrap().is_some());

        drop(light);
        let lights: Vec<_> = (0..3)
            .map(|_| try_acquire(&slots, SlotPool::Light).unwrap().unwrap())
            .collect();
        assert_eq!(lights.len(), 3);

        drop(mutants);
        assert!(try_acquire(&slots, SlotPool::Mutants).unwrap().is_some());
    }

    #[test]
    fn waits_for_a_held_slot_and_wakes_when_the_holder_drops() {
        let dir = TempDir::new().unwrap();
        let slots = dir.path().join("kagan-build-slots");
        let held = acquire(&slots, SlotPool::Heavy, || {}).unwrap();
        let (tx, rx) = mpsc::channel();
        let thread_slots = slots.clone();
        let waiting = tx.clone();
        let handle = thread::spawn(move || {
            let guard = acquire(&thread_slots, SlotPool::Heavy, || {
                waiting.send("waiting").unwrap();
            })
            .unwrap();
            tx.send("acquired").unwrap();
            drop(guard);
        });
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), "waiting");
        drop(held);
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), "acquired");
        handle.join().unwrap();
    }

    #[test]
    fn resolves_slots_under_git_common_dir() {
        let dir = TempDir::new().unwrap();
        let repo = dir.path().join("repo");
        fs::create_dir_all(&repo).unwrap();
        let mut command = Command::new("git");
        command.args(["init", "-q"]).current_dir(&repo);
        for key in git::GIT_HOOK_ENV {
            command.env_remove(key);
        }
        assert!(command.status().unwrap().success());

        let slots = slots_dir(&repo).unwrap();
        assert_eq!(slots, repo.join(".git").join("kagan-build-slots"));
        assert!(try_acquire(&slots, SlotPool::Heavy).unwrap().is_some());
        assert!(slots.join("heavy-1.lock").is_file());
    }
}
