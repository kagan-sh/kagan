use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use async_channel::{Sender, TrySendError};
use gpui::Entity;
use kg_domain::PluginId;
use serde::{Deserialize, Serialize};

use crate::Level;
use crate::area::{error, from_host, to_host, with_app};
use crate::manifest::{Grant, Sidecar as SidecarGrant};
use crate::module::{HostArguments, HostError, HostFuture, HostModule, HostValue};
use crate::process::{Processes, Running};
use crate::secret::Store;

static NEXT: AtomicU64 = AtomicU64::new(1);
const CRASH_WINDOW: Duration = Duration::from_secs(600);
const OUTPUT_TAIL: usize = 16 * 1024;
const RESTART_DELAYS: [Duration; 2] = [Duration::from_secs(1), Duration::from_secs(5)];

pub(crate) const DECLARATIONS: &str = include_str!("sidecar.d.ts");

mod supervisor;

pub(crate) use supervisor::bind_port;
use supervisor::{Run, make_status, supervise};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum SidecarState {
    Starting,
    Running,
    Restarting,
    Stopped,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SidecarStatus {
    pub(crate) seq: u64,
    pub(crate) program: String,
    pub(crate) state: SidecarState,
    pub(crate) port: u16,
    pub(crate) pid: Option<u32>,
    pub(crate) restarts: u32,
    pub(crate) exit_code: Option<i32>,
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
    match recent {
        0 | 1 => Restart::After(RESTART_DELAYS[0]),
        2 => Restart::After(RESTART_DELAYS[1]),
        _ => Restart::GiveUp,
    }
}

#[derive(Clone)]
pub(crate) struct Sidecar {
    shared: Arc<Shared>,
    processes: Entity<Processes>,
}

struct Shared {
    id: PluginId,
    data_dir: PathBuf,
    grant: Vec<SidecarGrant>,
    secrets: Store,
    inner: Mutex<Inner>,
}

struct Inner {
    status: Option<SidecarStatus>,
    seq: u64,
    closed: bool,
    active: Option<Active>,
    backoff: Option<Instant>,
    waiters: Vec<(u64, Sender<()>)>,
    next_waiter: u64,
}

impl Inner {
    fn notify(&mut self) {
        for (_, sender) in std::mem::take(&mut self.waiters) {
            let _ = sender.try_send(());
        }
    }

    fn publish(&mut self, status: SidecarStatus) -> SidecarStatus {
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

struct Active {
    kill: Sender<()>,
    config: RunConfig,
    stop_requested: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct RunConfig {
    program: String,
    args: Vec<String>,
    port: u16,
    env: BTreeMap<String, String>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn log(&self, level: Level, message: &str) {
        self.secrets.note(&self.id, level, message);
    }
}

fn program_label(program: &str) -> &str {
    Path::new(program)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(program)
}

impl Sidecar {
    pub(crate) fn new(
        id: PluginId,
        data_dir: PathBuf,
        grant: &Grant,
        secrets: Store,
        processes: Entity<Processes>,
    ) -> Self {
        Self {
            shared: Arc::new(Shared {
                id,
                data_dir,
                grant: grant.powers.sidecar.clone(),
                secrets,
                inner: Mutex::new(Inner {
                    status: None,
                    seq: 0,
                    closed: false,
                    active: None,
                    backoff: None,
                    waiters: Vec::new(),
                    next_waiter: 0,
                }),
            }),
            processes,
        }
    }

    pub(crate) fn close(&self) {
        let mut inner = self.shared.lock();
        if inner.closed {
            return;
        }
        inner.closed = true;
        inner.backoff = None;
        inner.notify();
    }

    pub(crate) fn kept(&self) -> Option<String> {
        let inner = self.shared.lock();
        let status = inner.status.as_ref()?;
        matches!(
            status.state,
            SidecarState::Starting | SidecarState::Running | SidecarState::Restarting
        )
        .then(|| {
            format!(
                "Keeps {} running on port {}.",
                program_label(&status.program),
                status.port
            )
        })
    }

    pub(crate) fn failure(&self) -> Option<String> {
        let inner = self.shared.lock();
        let status = inner.status.as_ref()?;
        (status.state == SidecarState::Failed).then(|| {
            format!(
                "{} stopped 3 times in 10 minutes. Turn the plugin off and on, or reload it, to try again.",
                program_label(&status.program)
            )
        })
    }

    #[cfg(all(test, unix))]
    pub(crate) async fn changed_after(&self, after: u64) -> Result<SidecarStatus, HostError> {
        wait_for(self.shared.clone(), move |status| status.seq > after).await
    }

    #[cfg(all(test, unix))]
    pub(crate) fn backoff_deadline(&self) -> Option<Instant> {
        self.shared.lock().backoff
    }

    fn status_json(&self) -> Result<HostValue, HostError> {
        let status = self.shared.lock().status.clone();
        match status {
            Some(status) => Ok(to_host(serde_json::to_value(status).map_err(error)?)),
            None => Ok(HostValue::Null),
        }
    }

    fn start(&self, arguments: &HostArguments) -> HostFuture {
        let plan = match self.plan(arguments) {
            Ok(plan) => plan,
            Err(error) => return error_future(error),
        };
        let (result_tx, result_rx) = async_channel::bounded(1);
        if let Err(error) = self.launch(plan, result_tx) {
            return error_future(error);
        }
        Box::pin(async move {
            let outcome = result_rx
                .recv()
                .await
                .map_err(|_| HostError::new("the plugin was unloaded").with_kind("unloaded"))?;
            let status = outcome?;
            Ok(to_host(serde_json::to_value(status).map_err(error)?))
        })
    }

    fn plan(&self, arguments: &HostArguments) -> Result<StartPlan, HostError> {
        let program = arguments
            .string(0)
            .map_err(|error| error.with_kind("invalid"))?
            .to_owned();
        let args: Vec<String> = arguments
            .value(1)
            .and_then(|value| serde_json::from_value(from_host(value)).map_err(error))
            .map_err(|error| error.with_kind("invalid"))?;
        let options: StartOptions = arguments
            .value(2)
            .and_then(|value| serde_json::from_value(from_host(value)).map_err(error))
            .map_err(|error| error.with_kind("invalid"))?;
        plan_start(
            &program,
            args,
            options,
            &self.shared.grant,
            &self.shared.data_dir,
        )
    }

    fn launch(
        &self,
        plan: StartPlan,
        result_tx: Sender<Result<SidecarStatus, HostError>>,
    ) -> Result<(), HostError> {
        let StartPlan {
            config,
            resolved,
            extra,
        } = plan;
        let shared = self.shared.clone();
        let processes = self.processes.clone();
        let setup = with_app(|cx| {
            let mut inner = shared.lock();
            if inner.closed {
                return Err(HostError::new("the plugin was unloaded").with_kind("unloaded"));
            }
            if let Some(active) = &inner.active {
                if active.config == config
                    && let Some(status) = &inner.status
                {
                    let _ = result_tx.try_send(Ok(status.clone()));
                    return Ok(());
                }
                return Err(
                    HostError::new("another kept program is running; stop it first")
                        .with_kind("program-running"),
                );
            }
            bind_port(config.port)?;
            let (kill, killed) = async_channel::bounded(1);
            let (finish, finished) = async_channel::bounded(1);
            inner.backoff = None;
            inner.active = Some(Active {
                kill: kill.clone(),
                config: config.clone(),
                stop_requested: false,
            });
            inner.publish(make_status(
                &config,
                SidecarState::Starting,
                None,
                0,
                None,
                String::new(),
            ));
            drop(inner);
            let executor = cx.background_executor().clone();
            let run = Run {
                shared: shared.clone(),
                config,
                resolved,
                extra,
                killed,
                finish,
                spawned: Some(result_tx),
                executor: executor.clone(),
                restarts: 0,
                crashes: Vec::new(),
            };
            let background = executor.spawn(async move {
                supervise(run).await;
            });
            let key = format!("sidecar-{}", NEXT.fetch_add(1, Ordering::Relaxed));
            let cleanup_key = key.clone();
            let owner = processes.downgrade();
            let task = cx.spawn(async move |cx| {
                background.await;
                let _ = owner.update(cx, |processes, _| processes.untrack(&cleanup_key));
            });
            processes.update(cx, |processes, _| {
                processes.track(
                    key,
                    Running {
                        kill,
                        finished,
                        task,
                    },
                );
            });
            Ok(())
        });
        setup?
    }

    fn stop(&self) -> HostFuture {
        let shared = self.shared.clone();
        let wait = {
            let mut inner = shared.lock();
            if inner.closed {
                return error_future(
                    HostError::new("the plugin was unloaded").with_kind("unloaded"),
                );
            }
            if let Some(active) = &mut inner.active {
                active.stop_requested = true;
                match active.kill.try_send(()) {
                    Ok(()) | Err(TrySendError::Full(())) => true,
                    Err(TrySendError::Closed(())) => {
                        return error_future(
                            HostError::new("the plugin was unloaded").with_kind("unloaded"),
                        );
                    }
                }
            } else {
                if inner
                    .status
                    .as_ref()
                    .is_some_and(|status| status.state != SidecarState::Stopped)
                    && let Some(old) = inner.status.take()
                {
                    inner.publish(SidecarStatus {
                        seq: 0,
                        program: old.program,
                        state: SidecarState::Stopped,
                        port: old.port,
                        pid: None,
                        restarts: old.restarts,
                        exit_code: None,
                        tail: String::new(),
                    });
                }
                false
            }
        };
        Box::pin(async move {
            if wait {
                wait_for(shared, |status| status.state == SidecarState::Stopped).await?;
            }
            Ok(HostValue::Null)
        })
    }

    fn changed(&self, arguments: &HostArguments) -> HostFuture {
        let after = match arguments.integer(0) {
            Ok(after) => match u64::try_from(after) {
                Ok(after) => after,
                Err(_) => {
                    return error_future(
                        HostError::new("afterSeq must be a non-negative whole number")
                            .with_kind("invalid"),
                    );
                }
            },
            Err(error) => return error_future(error.with_kind("invalid")),
        };
        let shared = self.shared.clone();
        Box::pin(async move {
            let status = wait_for(shared, move |status| status.seq > after).await?;
            Ok(to_host(serde_json::to_value(status).map_err(error)?))
        })
    }
}

fn error_future(error: HostError) -> HostFuture {
    Box::pin(async move { Err(error) })
}

pub(crate) struct StartPlan {
    config: RunConfig,
    resolved: PathBuf,
    extra: Vec<(OsString, OsString)>,
}

pub(crate) fn plan_start(
    program: &str,
    args: Vec<String>,
    options: StartOptions,
    grant: &[SidecarGrant],
    data_dir: &Path,
) -> Result<StartPlan, HostError> {
    let env = options.env.unwrap_or_default();
    let Some(entry) = grant.iter().find(|entry| entry.program == program).cloned() else {
        return Err(
            HostError::new(format!("program {program} is not granted for sidecar"))
                .with_kind("not-granted"),
        );
    };
    if !entry.ports.contains(&options.port) {
        return Err(HostError::new(format!(
            "port {} is not declared for sidecar {program}",
            options.port
        ))
        .with_kind("port-not-declared"));
    }
    for key in env.keys() {
        if !entry.allow_env.contains(key) {
            return Err(HostError::new(format!(
                "environment variable {key} is not granted for sidecar"
            ))
            .with_kind("not-granted"));
        }
    }
    let extra = crate::process::env_options(&entry.allow_env, Some(env.clone()), "sidecar")
        .map_err(|error| error.with_kind("invalid"))?;
    let resolved = crate::process::resolve_data(program, data_dir)
        .map_err(|error| error.with_kind("invalid"))?;
    Ok(StartPlan {
        config: RunConfig {
            program: program.to_owned(),
            args,
            port: options.port,
            env,
        },
        resolved,
        extra,
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct StartOptions {
    port: u16,
    env: Option<BTreeMap<String, String>>,
}

#[cfg(test)]
impl StartOptions {
    pub(crate) fn new(port: u16, env: BTreeMap<String, String>) -> Self {
        Self {
            port,
            env: Some(env),
        }
    }
}

pub(crate) fn module(sidecar: &Sidecar) -> HostModule {
    let status = sidecar.clone();
    let start = sidecar.clone();
    let stop = sidecar.clone();
    let changed = sidecar.clone();
    HostModule::new("kagan/sidecar")
        .declarations(DECLARATIONS)
        .function("status", move |_| status.status_json())
        .async_function("start", move |arguments| Ok(start.start(arguments)))
        .async_function("stop", move |_| Ok(stop.stop()))
        .async_function("changed", move |arguments| Ok(changed.changed(arguments)))
}

async fn wait_for(
    shared: Arc<Shared>,
    ready: impl Fn(&SidecarStatus) -> bool + Send + 'static,
) -> Result<SidecarStatus, HostError> {
    loop {
        let (receiver, id) = {
            let mut inner = shared.lock();
            if inner.closed {
                return Err(HostError::new("the plugin was unloaded").with_kind("unloaded"));
            }
            if let Some(status) = &inner.status
                && ready(status)
            {
                return Ok(status.clone());
            }
            let (sender, receiver) = async_channel::bounded(1);
            let id = inner.next_waiter;
            inner.next_waiter += 1;
            inner.waiters.push((id, sender));
            (receiver, id)
        };
        let guard = WaitGuard {
            shared: shared.clone(),
            id,
        };
        let woken = receiver.recv().await;
        drop(guard);
        if woken.is_err() {
            return Err(HostError::new("the plugin was unloaded").with_kind("unloaded"));
        }
    }
}

struct WaitGuard {
    shared: Arc<Shared>,
    id: u64,
}

impl Drop for WaitGuard {
    fn drop(&mut self) {
        let mut inner = self.shared.lock();
        inner.waiters.retain(|(id, _)| *id != self.id);
    }
}
