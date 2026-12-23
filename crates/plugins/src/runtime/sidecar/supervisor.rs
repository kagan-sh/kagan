use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_channel::{Receiver, Sender};
use futures::FutureExt as _;
use kg_core::Runtime;
use kg_process::Process;

use crate::Level;
use crate::module::HostError;

use super::child::{ChildRun, spawn_child};
use super::state::{
    Restart, RunConfig, Shared, SidecarReason, SidecarState, SidecarStatus, crash_limit_summary,
    program_label, restart_policy,
};
use crate::runtime::error_kind::{HostErrorKind, unloaded};

pub(super) struct Run {
    pub(super) shared: Arc<Shared>,
    pub(super) config: RunConfig,
    pub(super) resolved: PathBuf,
    pub(super) extra: Vec<(OsString, OsString)>,
    pub(super) killed: Receiver<()>,
    pub(super) finish: Sender<()>,
    pub(super) spawned: Option<Sender<Result<SidecarStatus, HostError>>>,
    pub(super) runtime: Runtime,
    pub(super) restarts: u32,
    pub(super) crashes: Vec<Instant>,
    pub(super) previous_status: Option<SidecarStatus>,
}

impl Run {
    pub(super) async fn run(mut self) {
        let _finish = self.finish.clone();
        if self.killed.is_closed() || self.shared.lock().closed {
            end_control(&self.shared, &self.config, Control::Unload, self.restarts);
            if let Some(reply) = self.spawned.take() {
                let _ = reply.send(Err(unloaded())).await;
            }
            return;
        }
        if let Err(error) = bind_port(self.config.port) {
            {
                let previous = self.previous_status.take();
                let mut inner = self.shared.lock();
                inner.active = None;
                inner.backoff = None;
                inner.status = previous;
                inner.notify();
            }
            if let Some(reply) = self.spawned.take() {
                let _ = reply.send(Err(error)).await;
            }
            return;
        }
        let mut current = match self.spawn() {
            Ok(child) => child,
            Err(error) => {
                finish_state(
                    &self.shared,
                    &self.config,
                    SidecarState::Stopped,
                    self.restarts,
                    None,
                    Some(SidecarReason::Invalid),
                    String::new(),
                );
                if let Some(reply) = self.spawned.take() {
                    let _ = reply.send(Err(error)).await;
                }
                return;
            }
        };
        let status = publish_running(&self.shared, &self.config, current.pid, self.restarts);
        if let Some(reply) = self.spawned.take() {
            let _ = reply.send(Ok(status)).await;
        }
        loop {
            let exit = match wait_child(&mut current.process, &self.killed).await {
                WaitOutcome::Exited(result) => result,
                WaitOutcome::Control(control) => {
                    let _ = current.finish().await;
                    end_control(&self.shared, &self.config, control, self.restarts);
                    return;
                }
            };
            let tail = current.finish().await;
            let last_exit = match &exit {
                Ok(status) => status.code(),
                Err(error) => {
                    self.shared.log(
                        Level::Warn,
                        &format!(
                            "sidecar {} wait failed: {error}",
                            program_label(&self.config.program)
                        ),
                    );
                    None
                }
            };
            log_exit(&self.shared, &self.config, last_exit, &tail);
            self.crashes.push(Instant::now());
            match self.restart(last_exit, tail, SidecarReason::Crashed).await {
                Some(child) => current = child,
                None => return,
            }
        }
    }

    fn spawn(&self) -> Result<ChildRun, HostError> {
        spawn_child(
            &self.shared,
            &self.resolved,
            &self.config.args,
            &self.extra,
            &self.runtime,
        )
    }

    async fn restart(
        &mut self,
        mut last_exit: Option<i32>,
        mut last_tail: String,
        mut last_reason: SidecarReason,
    ) -> Option<ChildRun> {
        loop {
            match restart_policy(&self.crashes, Instant::now()) {
                Restart::GiveUp => {
                    finish_state(
                        &self.shared,
                        &self.config,
                        SidecarState::Failed,
                        self.restarts,
                        last_exit,
                        Some(last_reason),
                        last_tail.clone(),
                    );
                    self.shared.log(
                        Level::Error,
                        &format!(
                            "{}; not restarting ({last_reason:?}): exit {:?}: {last_tail}",
                            crash_limit_summary(program_label(&self.config.program)),
                            last_exit
                        ),
                    );
                    return None;
                }
                Restart::After(delay) => {
                    self.restarts = self.restarts.saturating_add(1);
                    publish_restarting(
                        &self.shared,
                        &self.config,
                        self.restarts,
                        last_exit,
                        last_reason,
                        last_tail.clone(),
                        delay,
                    );
                    match wait_backoff(&self.runtime, delay, &self.killed).await {
                        Backoff::Ready => {
                            let mut inner = self.shared.lock();
                            inner.backoff = None;
                            if inner.closed || self.killed.is_closed() {
                                drop(inner);
                                end_control(
                                    &self.shared,
                                    &self.config,
                                    Control::Unload,
                                    self.restarts,
                                );
                                return None;
                            }
                        }
                        Backoff::Control(control) => {
                            end_control(&self.shared, &self.config, control, self.restarts);
                            return None;
                        }
                    }
                    let started = bind_port(self.config.port)
                        .map_err(|error| (SidecarReason::PortBusy, error))
                        .and_then(|()| {
                            self.spawn()
                                .map_err(|error| (SidecarReason::Invalid, error))
                        });
                    match started {
                        Ok(child) => {
                            publish_running(&self.shared, &self.config, child.pid, self.restarts);
                            return Some(child);
                        }
                        Err((reason, error)) => {
                            self.shared.log(
                                Level::Warn,
                                &format!(
                                    "{} cannot restart: {error}",
                                    program_label(&self.config.program)
                                ),
                            );
                            last_exit = None;
                            last_tail = String::new();
                            last_reason = reason;
                            self.crashes.push(Instant::now());
                        }
                    }
                }
            }
        }
    }
}

fn end_control(shared: &Shared, config: &RunConfig, control: Control, restarts: u32) {
    match control {
        Control::Stop => {
            finish_state(
                shared,
                config,
                SidecarState::Stopped,
                restarts,
                None,
                None,
                String::new(),
            );
        }
        Control::Unload => {
            let mut inner = shared.lock();
            inner.active = None;
            inner.backoff = None;
            inner.closed = true;
            inner.notify();
        }
    }
}

pub(super) fn make_status(
    config: &RunConfig,
    state: SidecarState,
    pid: Option<u32>,
    restarts: u32,
    exit_code: Option<i32>,
    reason: Option<SidecarReason>,
    tail: String,
) -> SidecarStatus {
    SidecarStatus {
        seq: 0,
        program: config.program.clone(),
        state,
        port: config.port,
        pid,
        restarts,
        exit_code,
        reason,
        tail,
    }
}

fn publish_running(shared: &Shared, config: &RunConfig, pid: u32, restarts: u32) -> SidecarStatus {
    let mut inner = shared.lock();
    inner.publish(make_status(
        config,
        SidecarState::Running,
        Some(pid),
        restarts,
        None,
        None,
        String::new(),
    ))
}

fn publish_restarting(
    shared: &Shared,
    config: &RunConfig,
    restarts: u32,
    exit_code: Option<i32>,
    reason: SidecarReason,
    tail: String,
    delay: Duration,
) -> SidecarStatus {
    let mut inner = shared.lock();
    inner.backoff = Some(Instant::now() + delay);
    inner.publish(make_status(
        config,
        SidecarState::Restarting,
        None,
        restarts,
        exit_code,
        Some(reason),
        tail,
    ))
}

fn finish_state(
    shared: &Shared,
    config: &RunConfig,
    state: SidecarState,
    restarts: u32,
    exit_code: Option<i32>,
    reason: Option<SidecarReason>,
    tail: String,
) -> SidecarStatus {
    let mut inner = shared.lock();
    let stop_requested = inner
        .active
        .as_ref()
        .is_some_and(|active| active.stop_requested);
    inner.active = None;
    inner.backoff = None;
    let (state, exit_code, reason, tail) = if stop_requested && state == SidecarState::Failed {
        (SidecarState::Stopped, None, None, String::new())
    } else {
        (state, exit_code, reason, tail)
    };
    inner.publish(make_status(
        config, state, None, restarts, exit_code, reason, tail,
    ))
}

fn log_exit(shared: &Shared, config: &RunConfig, exit_code: Option<i32>, tail: &str) {
    let code = exit_code.map_or_else(|| "signal".to_owned(), |code| code.to_string());
    shared.log(
        Level::Warn,
        &format!(
            "sidecar {} exited with code {code}: {tail}",
            program_label(&config.program)
        ),
    );
}

pub(crate) fn bind_port(port: u16) -> Result<(), HostError> {
    let busy = || HostErrorKind::PortBusy.error(format!("port {port} is busy"));
    let listener = std::net::TcpListener::bind(("127.0.0.1", port)).map_err(|_| busy())?;
    drop(listener);
    match std::net::TcpListener::bind((std::net::Ipv6Addr::LOCALHOST, port)) {
        Ok(listener) => drop(listener),
        Err(error) if error.kind() == std::io::ErrorKind::AddrInUse => return Err(busy()),
        Err(_) => {}
    }
    Ok(())
}

enum WaitOutcome {
    Exited(std::io::Result<std::process::ExitStatus>),
    Control(Control),
}

#[derive(Clone, Copy)]
enum Control {
    Stop,
    Unload,
}

enum Backoff {
    Ready,
    Control(Control),
}

fn control(message: Result<(), async_channel::RecvError>) -> Control {
    match message {
        Ok(()) => Control::Stop,
        Err(_) => Control::Unload,
    }
}

async fn wait_child(process: &mut Process, killed: &Receiver<()>) -> WaitOutcome {
    futures::select_biased! {
        message = killed.recv().fuse() => WaitOutcome::Control(control(message)),
        status = process.child().status().fuse() => WaitOutcome::Exited(status),
    }
}

async fn wait_backoff(runtime: &Runtime, delay: Duration, killed: &Receiver<()>) -> Backoff {
    futures::select_biased! {
        message = killed.recv().fuse() => Backoff::Control(control(message)),
        () = runtime.timer(delay).fuse() => Backoff::Ready,
    }
}
