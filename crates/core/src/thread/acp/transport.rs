#![expect(
    clippy::disallowed_types,
    reason = "temporary W0-B allowlist: std::process::Command call sites are cleaned up in W1 and W2"
)]
use std::collections::VecDeque;
#[cfg(unix)]
use std::fs::File;
use std::process::{ExitStatus, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures::SinkExt as _;
use kg_domain::TEXT_MAX;
use kg_process::{Process, UNSET_ENV};
use kg_terminal::Exit;

use crate::runtime::Runtime;

use super::event::{AcpError, AcpEvent};
use super::proto::{self, Message};
use super::start::Launch;

#[derive(Clone, Default)]
pub(super) struct Progress(Arc<AtomicU64>);

impl Progress {
    pub(super) fn new() -> Self {
        Self::default()
    }

    pub(super) fn bump(&self) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }

    pub(super) fn generation(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

pub(super) const EXIT_GRACE: Duration = Duration::from_secs(2);
const EXIT_POLL: Duration = Duration::from_millis(20);
const TAIL_LINES: usize = 20;
const LINE_MAX: usize = TEXT_MAX;
const READ_BUF: usize = 8192;
const WORKER_STACK: usize = 512 * 1024;
pub(super) const READ_BACKLOG: usize = 64;
pub(super) const QUEUE_BACKLOG: usize = 256;

pub(super) struct Transport {
    pub(super) lines: async_channel::Receiver<String>,
    pub(super) frames: futures::channel::mpsc::Sender<Message>,
    pub(super) inbound: futures::channel::mpsc::Receiver<Message>,
    pub(super) outbound: futures::channel::mpsc::UnboundedSender<Message>,
}

pub(super) fn spawn(launch: &Launch) -> Result<Process, AcpError> {
    let mut command = std::process::Command::new(&launch.program);
    for key in UNSET_ENV {
        command.env_remove(key);
    }
    command.args(&launch.args).current_dir(&launch.cwd).envs(
        launch
            .env
            .iter()
            .map(|(key, value)| (key.as_os_str(), value.as_os_str())),
    );
    Process::spawn(command, Stdio::piped(), Stdio::piped(), Stdio::piped()).map_err(|source| {
        AcpError::Spawn {
            program: launch.program.display().to_string(),
            cwd: launch.cwd.display().to_string(),
            source,
        }
    })
}

pub(super) fn remember(tail: &Arc<Mutex<VecDeque<String>>>, line: String) {
    let Ok(mut tail) = tail.lock() else {
        return;
    };
    if tail.len() == TAIL_LINES {
        tail.pop_front();
    }
    tail.push_back(line);
}

pub(super) fn tail_text(tail: &Arc<Mutex<VecDeque<String>>>) -> Option<String> {
    let tail = tail.lock().ok()?;
    (!tail.is_empty()).then(|| {
        format!(
            "the agent said: {}",
            tail.iter().cloned().collect::<Vec<_>>().join("\n")
        )
    })
}

pub(super) trait Output: Send {
    fn fill(&mut self, into: &mut [u8]) -> Option<usize>;
}

pub(super) trait Input: Send {
    fn write_line(&mut self, line: &[u8]) -> bool;
}

#[cfg(unix)]
impl Output for std::io::BufReader<File> {
    fn fill(&mut self, into: &mut [u8]) -> Option<usize> {
        match std::io::Read::read(self, into) {
            Ok(0) | Err(_) => None,
            Ok(read) => Some(read),
        }
    }
}

#[cfg(unix)]
impl Input for File {
    fn write_line(&mut self, line: &[u8]) -> bool {
        use std::io::Write as _;
        self.write_all(line).is_ok() && self.flush().is_ok()
    }
}

#[cfg(windows)]
struct Read<R>(futures::io::BufReader<R>);

#[cfg(windows)]
impl<R> Output for Read<R>
where
    R: futures::AsyncRead + Unpin + Send,
{
    fn fill(&mut self, into: &mut [u8]) -> Option<usize> {
        use futures::AsyncReadExt as _;
        match futures::executor::block_on(self.0.read(into)) {
            Ok(0) | Err(_) => None,
            Ok(read) => Some(read),
        }
    }
}

#[cfg(windows)]
struct Write<W>(W);

#[cfg(windows)]
impl<W> Input for Write<W>
where
    W: futures::AsyncWrite + Unpin + Send,
{
    fn write_line(&mut self, line: &[u8]) -> bool {
        use futures::AsyncWriteExt as _;
        futures::executor::block_on(self.0.write_all(line)).is_ok()
    }
}

pub(super) fn carry(
    process: &mut Process,
    tail: &Arc<Mutex<VecDeque<String>>>,
    progress: &Progress,
) -> Result<Transport, AcpError> {
    let (input, output, errors) = pipes(process)?;
    let reader = Arc::clone(tail);
    let stderr_progress = progress.clone();
    worker("kg-acp-stderr", move || {
        read_lines(errors, stderr_progress, |line| remember(&reader, line));
    })?;
    // Bounded, so an agent that floods its output waits for kagan instead of growing the queue.
    let (lines, read) = async_channel::bounded(READ_BACKLOG);
    let output_progress = progress.clone();
    worker("kg-acp-read", move || {
        read_lines(output, output_progress, |line| {
            let _ = lines.send_blocking(line);
        });
    })?;
    let (frames, inbound) = futures::channel::mpsc::channel::<Message>(QUEUE_BACKLOG);
    let (outbound, written) = futures::channel::mpsc::unbounded::<Message>();
    worker("kg-acp-write", move || write_frames(input, written))?;
    Ok(Transport {
        lines: read,
        frames,
        inbound,
        outbound,
    })
}

pub(super) fn worker(name: &str, body: impl FnOnce() + Send + 'static) -> Result<(), AcpError> {
    std::thread::Builder::new()
        .name(name.into())
        .stack_size(WORKER_STACK)
        .spawn(body)
        .map(|_| ())
        .map_err(AcpError::Pipes)
}

pub(super) fn read_lines(output: impl Output, progress: Progress, mut on_line: impl FnMut(String)) {
    let mut lines = Lines::new(output).with_progress(progress);
    while let Some(line) = lines.next() {
        on_line(line);
    }
}

pub(super) struct Lines<O> {
    output: O,
    buf: Vec<u8>,
    pos: usize,
    filled: usize,
    noted: bool,
    progress: Option<Progress>,
}

impl<O: Output> Lines<O> {
    pub(super) fn new(output: O) -> Self {
        Self {
            output,
            buf: vec![0; READ_BUF],
            pos: 0,
            filled: 0,
            noted: false,
            progress: None,
        }
    }

    pub(super) fn with_progress(mut self, progress: Progress) -> Self {
        self.progress = Some(progress);
        self
    }

    // The rest of a too-long line is read and dropped, so a sender that never ends a line cannot grow kagan's memory.
    pub(super) fn next(&mut self) -> Option<String> {
        let mut line = Vec::new();
        loop {
            if self.pos == self.filled {
                self.pos = 0;
                let Some(read) = self.output.fill(&mut self.buf) else {
                    self.filled = 0;
                    return (!line.is_empty()).then(|| text(line));
                };
                if let Some(progress) = &self.progress {
                    progress.bump();
                }
                self.filled = read;
            }
            let slice = &self.buf[self.pos..self.filled];
            let end = slice.iter().position(|&byte| byte == b'\n');
            let taken = end.map_or(slice.len(), |at| at + 1);
            let room = LINE_MAX.saturating_sub(line.len());
            let kept = taken.min(room);
            if kept < taken && !self.noted {
                self.noted = true;
                crate::log::error(format_args!(
                    "the agent sent more than {} KiB on one line, so kagan cut it",
                    LINE_MAX / 1024
                ));
            }
            line.extend_from_slice(&slice[..kept]);
            self.pos += taken;
            if end.is_some() {
                return Some(text(line));
            }
        }
    }
}

fn text(mut line: Vec<u8>) -> String {
    while matches!(line.last(), Some(b'\n' | b'\r')) {
        line.pop();
    }
    match String::from_utf8(line) {
        Ok(text) => text,
        Err(error) => String::from_utf8_lossy(error.as_bytes()).into_owned(),
    }
}

fn write_frames(
    mut input: impl Input,
    mut written: futures::channel::mpsc::UnboundedReceiver<Message>,
) {
    use futures::StreamExt as _;
    while let Some(message) = futures::executor::block_on(written.next()) {
        let Some(mut line) = message.to_json() else {
            continue;
        };
        line.push('\n');
        if !input.write_line(line.as_bytes()) {
            return;
        }
    }
}

#[cfg(unix)]
macro_rules! wrap_pipes {
    ($input:expr, $output:expr, $errors:expr) => {
        Ok((
            pipe($input)?,
            std::io::BufReader::new(pipe($output)?),
            std::io::BufReader::new(pipe($errors)?),
        ))
    };
}

#[cfg(windows)]
macro_rules! wrap_pipes {
    ($input:expr, $output:expr, $errors:expr) => {
        Ok((
            Write($input),
            Read(futures::io::BufReader::new($output)),
            Read(futures::io::BufReader::new($errors)),
        ))
    };
}

pub(super) fn pipes(
    process: &mut Process,
) -> Result<
    (
        impl Input + 'static,
        impl Output + 'static,
        impl Output + 'static,
    ),
    AcpError,
> {
    let child = process.child();
    let (Some(input), Some(output), Some(errors)) =
        (child.stdin.take(), child.stdout.take(), child.stderr.take())
    else {
        return Err(AcpError::NoPipes);
    };
    wrap_pipes!(input, output, errors)
}

#[cfg(unix)]
fn pipe<P>(from: P) -> Result<File, AcpError>
where
    P: TryInto<std::os::fd::OwnedFd>,
    P::Error: std::fmt::Display,
{
    let fd = from
        .try_into()
        .map_err(|error: P::Error| AcpError::Pipes(std::io::Error::other(error.to_string())))?;
    blocking(fd)
}

#[cfg(unix)]
fn blocking(fd: std::os::fd::OwnedFd) -> Result<File, AcpError> {
    use rustix::fs::{OFlags, fcntl_getfl, fcntl_setfl};
    let flags = fcntl_getfl(&fd).map_err(|error| AcpError::Pipes(error.into()))?;
    fcntl_setfl(&fd, flags & !OFlags::NONBLOCK).map_err(|error| AcpError::Pipes(error.into()))?;
    Ok(File::from(fd))
}

pub(super) async fn pump(
    lines: async_channel::Receiver<String>,
    mut frames: futures::channel::mpsc::Sender<Message>,
    connection: impl Future<Output = Result<(), AcpError>>,
    runtime: &Runtime,
) -> Result<(), AcpError> {
    let mut connection = Box::pin(connection);
    loop {
        let next = std::pin::pin!(lines.recv());
        match futures::future::select(next, connection.as_mut()).await {
            futures::future::Either::Left((Ok(line), _)) => {
                // A line that is not a message is the agent printing for itself, such as a
                // test harness's summary as it ends. It is not asking anything, so there is
                // nothing to answer, and an answer would be a write to a pipe the ending
                // agent may have closed: that failed write is then reported as its failure.
                if let Some(message) = proto::parse(&line) {
                    let mut sending = Box::pin(frames.send(message));
                    match futures::future::select(sending.as_mut(), connection.as_mut()).await {
                        futures::future::Either::Left((Ok(()), _)) => {}
                        futures::future::Either::Left((Err(_), _)) => return Ok(()),
                        futures::future::Either::Right((result, _)) => return result,
                    }
                }
            }
            futures::future::Either::Left((Err(_), _)) => {
                // The agent stopped writing. The connection still reads the frames queued
                // ahead of that end, so it is polled until it has answered them.
                frames.close_channel();
                return match futures::future::select(connection.as_mut(), runtime.timer(EXIT_GRACE))
                    .await
                {
                    futures::future::Either::Left((result, _)) => result,
                    futures::future::Either::Right(_) => Ok(()),
                };
            }
            futures::future::Either::Right((result, _)) => return result,
        }
    }
}

pub(super) async fn send(events: &async_channel::Sender<AcpEvent>, event: AcpEvent) {
    let _ = events.send(event).await;
}

pub(super) fn join(failure: Option<String>, tail: Option<String>) -> Option<String> {
    match (failure, tail) {
        (Some(failure), Some(tail)) => Some(format!("{failure}\n{tail}")),
        (failure, tail) => failure.or(tail),
    }
}

pub(super) async fn exit_status(process: &mut Process, runtime: &Runtime) -> Option<Exit> {
    let started = Instant::now();
    loop {
        match process.child().try_status() {
            Ok(Some(status)) => return exit_of(status),
            Ok(None) if started.elapsed() < EXIT_GRACE => runtime.timer(EXIT_POLL).await,
            Ok(None) => {
                process.kill();
                return killed(process, runtime).await;
            }
            Err(_) => return None,
        }
    }
}

async fn killed(process: &mut Process, runtime: &Runtime) -> Option<Exit> {
    for _ in 0..10 {
        if let Ok(Some(status)) = process.child().try_status() {
            return exit_of(status);
        }
        runtime.timer(EXIT_POLL).await;
    }
    None
}

fn exit_of(status: ExitStatus) -> Option<Exit> {
    #[cfg(unix)]
    if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(&status) {
        return Some(Exit::Signal(signal));
    }
    status.code().map(exit_code)
}

pub(super) fn exit_code(code: i32) -> Exit {
    Exit::Code(code.cast_unsigned())
}

#[cfg(test)]
#[path = "transport_test.rs"]
mod tests;
