use std::collections::VecDeque;
use std::ffi::OsString;
use std::path::Path;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::task::Poll;

use async_channel::Sender;
use futures::future::{Either, select};
use futures::io::{AsyncRead, AsyncReadExt as _};
use kg_core::{Runtime, RuntimeTask};
use kg_process::Process;

use crate::module::HostError;

use super::state::{OUTPUT_TAIL, Shared};
use crate::runtime::error_kind::HostErrorKind;

type Tail = Arc<Mutex<VecDeque<u8>>>;

struct Reader {
    _task: RuntimeTask<()>,
    drain: Sender<Sender<()>>,
}

pub(super) struct ChildRun {
    pub(super) process: Process,
    pub(super) pid: u32,
    readers: Vec<Reader>,
    tail: Tail,
}

impl ChildRun {
    pub(super) async fn finish(mut self) -> String {
        self.process.kill();
        let _ = self.process.child().status().await;
        for reader in &self.readers {
            let (done, drained) = async_channel::bounded(1);
            if reader.drain.send(done).await.is_ok() {
                let _ = drained.recv().await;
            }
        }
        let ring = kg_process::lock(&self.tail);
        String::from_utf8_lossy(&ring.iter().copied().collect::<Vec<_>>()).into_owned()
    }
}

pub(super) fn spawn_child(
    shared: &Shared,
    resolved: &Path,
    args: &[String],
    extra: &[(OsString, OsString)],
    runtime: &Runtime,
) -> Result<ChildRun, HostError> {
    let command = crate::process::command(
        resolved,
        crate::process::ProgramOrigin::DataDir,
        args,
        &shared.data_dir,
        crate::process::EnvMode::Isolated,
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
        drain(stdout, tail.clone(), runtime),
        drain(stderr, tail.clone(), runtime),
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
    runtime: &Runtime,
) -> Reader {
    let (drain, requests) = async_channel::unbounded::<Sender<()>>();
    let task = runtime.spawn(async move {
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
    let mut ring = kg_process::lock(tail);
    ring.extend(bytes.iter().copied());
    let excess = ring.len().saturating_sub(OUTPUT_TAIL);
    ring.drain(..excess);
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
