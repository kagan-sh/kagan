use std::collections::VecDeque;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::Poll;
use std::time::{Duration, Instant};

use async_channel::{Receiver, Sender};
use futures::FutureExt as _;
use futures::future::{Either, select};
use futures::io::{AsyncRead, AsyncReadExt as _};
use gpui::{BackgroundExecutor, Task};
use kg_process::Process;

use crate::Level;
use crate::module::HostError;

use super::{
    OUTPUT_TAIL, Restart, RunConfig, Shared, SidecarReason, SidecarState, SidecarStatus,
    crash_limit_summary, program_label, restart_policy,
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
    pub(super) executor: BackgroundExecutor,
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
        let mut current = match spawn_child(
            &self.shared,
            &self.resolved,
            &self.config.args,
            &self.extra,
            &self.executor,
        ) {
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
                    match wait_backoff(&self.executor, delay, &self.killed).await {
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
                    if let Err(error) = bind_port(self.config.port) {
                        self.shared.log(
                            Level::Warn,
                            &format!(
                                "{} cannot restart: {error}",
                                program_label(&self.config.program)
                            ),
                        );
                        last_exit = None;
                        last_tail = String::new();
                        last_reason = SidecarReason::PortBusy;
                        self.crashes.push(Instant::now());
                        continue;
                    }
                    match spawn_child(
                        &self.shared,
                        &self.resolved,
                        &self.config.args,
                        &self.extra,
                        &self.executor,
                    ) {
                        Ok(child) => {
                            publish_running(&self.shared, &self.config, child.pid, self.restarts);
                            return Some(child);
                        }
                        Err(error) => {
                            self.shared.log(
                                Level::Warn,
                                &format!(
                                    "{} cannot restart: {error}",
                                    program_label(&self.config.program)
                                ),
                            );
                            last_exit = None;
                            last_tail = String::new();
                            last_reason = SidecarReason::Invalid;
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

type Tail = Arc<Mutex<VecDeque<u8>>>;

struct Reader {
    _task: Task<()>,
    drain: Sender<Sender<()>>,
}

struct ChildRun {
    process: Process,
    pid: u32,
    readers: Vec<Reader>,
    tail: Tail,
}

impl ChildRun {
    async fn finish(mut self) -> String {
        self.process.kill();
        let _ = self.process.child().status().await;
        for reader in &self.readers {
            let (done, drained) = async_channel::bounded(1);
            if reader.drain.send(done).await.is_ok() {
                let _ = drained.recv().await;
            }
        }
        let ring = self.tail.lock().unwrap_or_else(PoisonError::into_inner);
        String::from_utf8_lossy(&ring.iter().copied().collect::<Vec<_>>()).into_owned()
    }
}

fn spawn_child(
    shared: &Shared,
    resolved: &Path,
    args: &[String],
    extra: &[(OsString, OsString)],
    executor: &BackgroundExecutor,
) -> Result<ChildRun, HostError> {
    let command = crate::process::command(
        resolved,
        true,
        args,
        &shared.data_dir,
        false,
        extra.to_vec(),
    )?;
    let mut process = Process::spawn(command, Stdio::null(), Stdio::piped(), Stdio::piped())
        .map_err(|error| {
            HostErrorKind::Invalid.error(format!("cannot start {}: {error}", resolved.display()))
        })?;
    let child = process.child();
    let stdout = crate::process::take_pipe(child.stdout.take(), "stdout")?;
    let stderr = crate::process::take_pipe(child.stderr.take(), "stderr")?;
    let pid = child.id();
    let tail: Tail = Arc::new(Mutex::new(VecDeque::new()));
    let readers = vec![
        drain(stdout, tail.clone(), executor),
        drain(stderr, tail.clone(), executor),
    ];
    Ok(ChildRun {
        process,
        pid,
        readers,
        tail,
    })
}

enum DrainEvent {
    Eof,
    Read(usize),
    Drain(Option<Sender<()>>),
}

fn drain(
    mut pipe: impl AsyncRead + Unpin + Send + 'static,
    tail: Tail,
    executor: &BackgroundExecutor,
) -> Reader {
    let (drain, requests) = async_channel::unbounded::<Sender<()>>();
    let task = executor.spawn(async move {
        let mut buffer = [0_u8; 4096];
        loop {
            let event = {
                let request = std::pin::pin!(requests.recv());
                let read = std::pin::pin!(pipe.read(&mut buffer));
                match select(request, read).await {
                    Either::Left((request, _read)) => DrainEvent::Drain(request.ok()),
                    Either::Right((read, _request)) => match read {
                        Ok(0) | Err(_) => DrainEvent::Eof,
                        Ok(read) => DrainEvent::Read(read),
                    },
                }
            };
            match event {
                DrainEvent::Read(read) => append_tail(&tail, &buffer[..read]),
                DrainEvent::Eof | DrainEvent::Drain(None) => break,
                DrainEvent::Drain(Some(done)) => {
                    let eof = drain_ready(&mut pipe, &tail, &mut buffer).await;
                    let _ = done.send(()).await;
                    if eof {
                        break;
                    }
                }
            }
        }
    });
    Reader { _task: task, drain }
}

const DRAIN_BUDGET: usize = 64 * 1024;

async fn drain_ready(
    pipe: &mut (impl AsyncRead + Unpin),
    tail: &Tail,
    buffer: &mut [u8; 4096],
) -> bool {
    let mut remaining = DRAIN_BUDGET;
    while remaining > 0 {
        let want = buffer.len().min(remaining);
        match futures::poll!(std::pin::pin!(pipe.read(&mut buffer[..want]))) {
            Poll::Pending => return false,
            Poll::Ready(Ok(0) | Err(_)) => return true,
            Poll::Ready(Ok(read)) => {
                append_tail(tail, &buffer[..read]);
                remaining -= read;
            }
        }
    }
    false
}

fn append_tail(tail: &Tail, bytes: &[u8]) {
    let mut ring = tail.lock().unwrap_or_else(PoisonError::into_inner);
    ring.extend(bytes.iter().copied());
    let excess = ring.len().saturating_sub(OUTPUT_TAIL);
    ring.drain(..excess);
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

async fn wait_backoff(
    executor: &BackgroundExecutor,
    delay: Duration,
    killed: &Receiver<()>,
) -> Backoff {
    futures::select_biased! {
        message = killed.recv().fuse() => Backoff::Control(control(message)),
        () = executor.timer(delay).fuse() => Backoff::Ready,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::pin::Pin;
    use std::sync::{Arc, Mutex};
    use std::task::{Context, Poll};

    use futures::io::AsyncRead;
    use gpui::TestAppContext;

    struct HeldPipe {
        bytes: Vec<u8>,
    }

    impl AsyncRead for HeldPipe {
        fn poll_read(
            mut self: Pin<&mut Self>,
            _cx: &mut Context<'_>,
            buffer: &mut [u8],
        ) -> Poll<std::io::Result<usize>> {
            if self.bytes.is_empty() {
                return Poll::Pending;
            }
            let read = self.bytes.len().min(buffer.len());
            buffer[..read].copy_from_slice(&self.bytes[..read]);
            self.bytes.drain(..read);
            Poll::Ready(Ok(read))
        }
    }

    struct EndlessPipe(usize);

    impl AsyncRead for EndlessPipe {
        fn poll_read(
            mut self: Pin<&mut Self>,
            _cx: &mut Context<'_>,
            buffer: &mut [u8],
        ) -> Poll<std::io::Result<usize>> {
            assert!(self.0 < super::DRAIN_BUDGET, "drain read past its budget");
            let read = buffer.len().min(super::DRAIN_BUDGET - self.0);
            self.0 += read;
            Poll::Ready(Ok(read))
        }
    }

    #[gpui::test]
    fn a_drain_reads_buffered_bytes_until_the_held_open_pipe_pends(cx: &mut TestAppContext) {
        let tail: super::Tail = Arc::new(Mutex::new(VecDeque::new()));
        let mut pipe = HeldPipe {
            bytes: b"ready\n".to_vec(),
        };
        let (eof, tail) = cx.foreground_executor().block_test(async move {
            let mut buffer = [0_u8; 4096];
            let eof = super::drain_ready(&mut pipe, &tail, &mut buffer).await;
            let ring = tail.lock().unwrap();
            (
                eof,
                String::from_utf8(ring.iter().copied().collect()).unwrap(),
            )
        });
        assert!(!eof);
        assert_eq!(tail, "ready\n");
    }

    #[gpui::test]
    fn a_drain_stops_at_its_byte_budget_when_the_writer_never_stops(cx: &mut TestAppContext) {
        let tail: super::Tail = Arc::new(Mutex::new(VecDeque::new()));
        let mut pipe = EndlessPipe(0);
        let (eof, len) = cx.foreground_executor().block_test(async move {
            let mut buffer = [0_u8; 4096];
            let eof = super::drain_ready(&mut pipe, &tail, &mut buffer).await;
            let ring = tail.lock().unwrap();
            (eof, ring.len())
        });
        assert!(!eof);
        assert_eq!(len, super::OUTPUT_TAIL);
    }
}
