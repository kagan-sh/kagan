use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use async_channel::Sender;
use kg_domain::PluginId;
use serde::Serialize;

use crate::Level;
use crate::manifest::Sidecar as SidecarGrant;
use crate::secret::Store;

const CRASH_WINDOW: Duration = Duration::from_secs(600);
const GIVE_UP_CRASHES: usize = 3;
pub(super) const OUTPUT_TAIL: usize = 16 * 1024;
const RESTART_DELAYS: [Duration; 2] = [Duration::from_secs(1), Duration::from_secs(5)];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum SidecarState {
    Starting,
    Running,
    Restarting,
    Stopped,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum SidecarReason {
    Crashed,
    PortBusy,
    Invalid,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SidecarStatus {
    pub(crate) seq: u64,
    pub(crate) program: String,
    pub(crate) state: SidecarState,
    pub(crate) port: u16,
    pub(crate) pid: Option<u32>,
    pub(crate) restarts: u32,
    pub(crate) exit_code: Option<i32>,
    pub(crate) reason: Option<SidecarReason>,
    pub(crate) tail: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Restart {
    After(Duration),
    GiveUp,
}

pub(crate) fn restart_policy(crashes: &[Instant], now: Instant) -> Restart {
    let recent = crashes
        .iter()
        .filter(|at| now.saturating_duration_since(**at) <= CRASH_WINDOW)
        .count();
    if recent <= 1 {
        Restart::After(RESTART_DELAYS[0])
    } else if recent < GIVE_UP_CRASHES {
        Restart::After(RESTART_DELAYS[1])
    } else {
        Restart::GiveUp
    }
}

pub(super) fn crash_limit_summary(program: &str) -> String {
    format!(
        "{program} stopped {GIVE_UP_CRASHES} times in {} minutes",
        CRASH_WINDOW.as_secs() / 60
    )
}

pub(super) struct Shared {
    pub(super) id: PluginId,
    pub(super) data_dir: PathBuf,
    pub(super) grant: Vec<SidecarGrant>,
    pub(super) secrets: Store,
    pub(super) inner: Mutex<Inner>,
}

pub(super) struct Inner {
    pub(super) status: Option<SidecarStatus>,
    pub(super) seq: u64,
    pub(super) closed: bool,
    pub(super) active: Option<Active>,
    pub(super) backoff: Option<Instant>,
    pub(super) waiters: Vec<(u64, Sender<()>)>,
    pub(super) next_waiter: u64,
}

impl Inner {
    pub(super) fn notify(&mut self) {
        for (_, sender) in std::mem::take(&mut self.waiters) {
            let _ = sender.try_send(());
        }
    }

    pub(super) fn publish(&mut self, status: SidecarStatus) -> SidecarStatus {
        self.seq += 1;
        let status = SidecarStatus {
            seq: self.seq,
            ..status
        };
        self.status = Some(status.clone());
        self.notify();
        status
    }
}

pub(super) struct Active {
    pub(super) kill: Sender<()>,
    pub(super) config: RunConfig,
    pub(super) stop_requested: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct RunConfig {
    pub(super) program: String,
    pub(super) args: Vec<String>,
    pub(super) port: u16,
    pub(super) env: BTreeMap<String, String>,
}

impl Shared {
    pub(super) fn lock(&self) -> MutexGuard<'_, Inner> {
        kg_process::lock(&self.inner)
    }

    pub(super) fn log(&self, level: Level, message: &str) {
        self.secrets.note(&self.id, level, message);
    }
}

pub(super) fn program_label(program: &str) -> &str {
    Path::new(program)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(program)
}
