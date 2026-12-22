use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use futures::future::{Either, select};
use kg_domain::{EventKind, NoticeSeverity};

use crate::runtime::Runtime;

use super::client::AcpEvent;
use super::transport;

pub(super) const SLOW_START: Duration = Duration::from_secs(10);
pub(super) const IDLE_BUDGET: Duration = Duration::from_secs(45);
pub(super) const MAX_STARTUP: Duration = Duration::from_secs(120);
const MIN_MAX_STARTUP_SECS: u64 = 10;
const MAX_MAX_STARTUP_SECS: u64 = 600;
const TIMEOUT_ENV: &str = "KG_AGENT_STARTUP_TIMEOUT_SECS";
const SLOW_NOTICE: &str = "Agent is still starting…";

#[derive(Clone, Default)]
pub(super) struct Progress(Arc<AtomicU64>);

impl Progress {
    pub(super) fn new() -> Self {
        Self::default()
    }

    pub(super) fn bump(&self) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }

    fn generation(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Timing {
    pub(super) slow_start: Duration,
    pub(super) idle_budget: Duration,
    pub(super) max_startup: Duration,
}

impl Timing {
    pub(super) fn from_env() -> Self {
        Self {
            slow_start: SLOW_START,
            idle_budget: IDLE_BUDGET,
            max_startup: Duration::from_secs(max_startup_secs(
                std::env::var(TIMEOUT_ENV).ok().as_deref(),
            )),
        }
    }
}

fn max_startup_secs(value: Option<&str>) -> u64 {
    value
        .and_then(|text| text.trim().parse::<u64>().ok())
        .map_or(MAX_STARTUP.as_secs(), |seconds| {
            seconds.clamp(MIN_MAX_STARTUP_SECS, MAX_MAX_STARTUP_SECS)
        })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Timeout {
    Idle(Duration),
    Max(Duration),
}

impl std::fmt::Display for Timeout {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Idle(duration) => write!(
                formatter,
                "the agent stopped responding during startup ({} s without progress)",
                duration.as_secs()
            ),
            Self::Max(duration) => write!(
                formatter,
                "the agent did not finish starting in {} s",
                duration.as_secs()
            ),
        }
    }
}

pub(super) enum Stop<E> {
    Failed(E),
    Timeout(Timeout),
}

fn poll_interval(timing: &Timing) -> Duration {
    let shortest = timing
        .slow_start
        .min(timing.idle_budget)
        .min(timing.max_startup);
    (shortest / 4)
        .max(Duration::from_millis(1))
        .min(Duration::from_millis(250))
}

fn remaining(deadline: Duration, elapsed: Duration) -> Duration {
    deadline
        .saturating_sub(elapsed)
        .max(Duration::from_millis(1))
}

pub(super) async fn watch<T, E>(
    work: impl Future<Output = Result<T, E>>,
    progress: Progress,
    events: &async_channel::Sender<AcpEvent>,
    runtime: &Runtime,
    timing: Timing,
) -> Result<T, Stop<E>> {
    let mut work = Box::pin(work);
    let started = runtime.now();
    let mut seen = progress.generation();
    let mut last_progress = started;
    let mut noticed = false;
    let tick = poll_interval(&timing);
    loop {
        let now = runtime.now();
        let generation = progress.generation();
        if generation != seen {
            seen = generation;
            last_progress = now;
        }
        let elapsed = now.saturating_duration_since(started);
        if elapsed >= timing.max_startup {
            return Err(Stop::Timeout(Timeout::Max(timing.max_startup)));
        }
        let idle = now.saturating_duration_since(last_progress);
        if idle >= timing.idle_budget {
            return Err(Stop::Timeout(Timeout::Idle(timing.idle_budget)));
        }
        if !noticed && elapsed >= timing.slow_start {
            noticed = true;
            transport::send(
                events,
                AcpEvent::Log(EventKind::Notice {
                    severity: NoticeSeverity::Info,
                    text: SLOW_NOTICE.into(),
                }),
            )
            .await;
        }
        let mut wait = tick;
        if !noticed {
            wait = wait.min(remaining(timing.slow_start, elapsed));
        }
        wait = wait
            .min(remaining(timing.max_startup, elapsed))
            .min(remaining(timing.idle_budget, idle));
        match select(work.as_mut(), runtime.timer(wait)).await {
            Either::Left((result, _)) => return result.map_err(Stop::Failed),
            Either::Right(_) => {}
        }
    }
}

#[cfg(test)]
#[path = "startup_test.rs"]
mod tests;
