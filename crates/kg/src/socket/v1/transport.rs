use std::{io, pin::Pin};

use kg_protocol::{FrameReader, NoiseReader, NoiseSession, NoiseWriter, encode_line};
use serde::Serialize;
use tokio::io::{
    AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader,
};

pub(crate) fn spawn_task<F>(future: F)
where
    F: Future<Output = ()> + Send + 'static,
{
    kg_core::tokio_runtime().spawn(future).detach();
}

pub(crate) async fn spawn_blocking<T>(work: impl FnOnce() -> T + Send + 'static) -> T
where
    T: Send + Unpin + 'static,
{
    kg_core::tokio_runtime().spawn_blocking(work).await
}

pub(crate) type BoxRead = Pin<Box<dyn AsyncRead + Send>>;
pub(crate) type BoxWrite = Pin<Box<dyn AsyncWrite + Send>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct NoiseInfo {
    pub(crate) handshake_hash: [u8; 32],
    pub(crate) remote_static: Option<[u8; 32]>,
    pub(crate) ik: bool,
}

pub(crate) struct Transport {
    pub(crate) incoming: Incoming,
    pub(crate) outgoing: Outgoing,
    pub(crate) noise: Option<NoiseInfo>,
}

impl Transport {
    pub(crate) fn plain<S>(stream: S) -> Self
    where
        S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
    {
        let (read, write) = tokio::io::split(stream);
        Self {
            incoming: Incoming::Plain(BufReader::new(box_read(read))),
            outgoing: Outgoing::Plain(box_write(write)),
            noise: None,
        }
    }

    pub(crate) fn noise<S>(stream: S, session: NoiseSession, ik: bool) -> Self
    where
        S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
    {
        let info = NoiseInfo {
            handshake_hash: session.handshake_hash(),
            remote_static: session.remote_static(),
            ik,
        };
        let (reader, writer) = session.split();
        let (read, write) = tokio::io::split(stream);
        Self {
            incoming: Incoming::Noise(NoiseIncoming {
                inner: box_read(read),
                reader,
                pending: Vec::new(),
                offset: 0,
            }),
            outgoing: Outgoing::Noise {
                inner: box_write(write),
                writer,
            },
            noise: Some(info),
        }
    }
}

fn box_read<R: AsyncRead + Send + 'static>(reader: R) -> BoxRead {
    Box::pin(reader)
}

fn box_write<W: AsyncWrite + Send + 'static>(writer: W) -> BoxWrite {
    Box::pin(writer)
}

pub(crate) enum Incoming {
    Plain(BufReader<BoxRead>),
    Noise(NoiseIncoming),
}

impl Incoming {
    pub(crate) async fn read_line(
        &mut self,
        frames: &mut FrameReader,
    ) -> io::Result<Option<String>> {
        match self {
            Self::Plain(reader) => read_buffered_line(reader, frames).await,
            Self::Noise(noise) => noise.read_line(frames).await,
        }
    }
}

async fn read_buffered_line<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    frames: &mut FrameReader,
) -> io::Result<Option<String>> {
    loop {
        let (take, line) = {
            let buf = loop {
                match reader.fill_buf().await {
                    Ok(buf) => break buf,
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                    Err(error) => return Err(error),
                }
            };
            frames.take_line(buf)?
        };
        reader.consume(take);
        if let Some(line) = line {
            return Ok(Some(line));
        }
        if take == 0 {
            return Ok(None);
        }
    }
}

pub(crate) struct NoiseIncoming {
    inner: BoxRead,
    reader: NoiseReader,
    pending: Vec<u8>,
    offset: usize,
}

impl NoiseIncoming {
    async fn read_line(&mut self, frames: &mut FrameReader) -> io::Result<Option<String>> {
        loop {
            if self.offset < self.pending.len() {
                let (take, line) = frames.take_line(&self.pending[self.offset..])?;
                self.offset += take;
                if self.offset >= self.pending.len() {
                    self.pending.clear();
                    self.offset = 0;
                }
                if let Some(line) = line {
                    return Ok(Some(line));
                }
                continue;
            }
            let limit = frames.max_frame_bytes().saturating_add(2);
            if let Some(message) = self.read_message(limit).await? {
                if message.is_empty() {
                    continue;
                }
                let missing_newline = message.last() != Some(&b'\n');
                self.pending = message;
                self.offset = 0;
                if missing_newline {
                    self.pending.push(b'\n');
                }
            } else {
                let (_, line) = frames.take_line(&[])?;
                return Ok(line);
            }
        }
    }

    async fn read_message(&mut self, max_bytes: usize) -> io::Result<Option<Vec<u8>>> {
        loop {
            let Some(frame) = read_frame_async(&mut self.inner).await? else {
                return self.reader.eof();
            };
            if let Some(message) = self.reader.accept_frame(&frame, max_bytes)? {
                return Ok(Some(message));
            }
        }
    }
}

pub(crate) async fn write_frame_async<W: AsyncWrite + Unpin>(
    writer: &mut W,
    frame: &[u8],
) -> io::Result<()> {
    let len = u16::try_from(frame.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "noise frame is too large"))?;
    writer.write_all(&len.to_be_bytes()).await?;
    writer.write_all(frame).await?;
    writer.flush().await
}

pub(crate) async fn read_frame_async<R: AsyncRead + Unpin>(
    reader: &mut R,
) -> io::Result<Option<Vec<u8>>> {
    let mut prefix = [0u8; 2];
    if !read_exact_or_eof(reader, &mut prefix).await? {
        return Ok(None);
    }
    let mut frame = vec![0u8; usize::from(u16::from_be_bytes(prefix))];
    reader.read_exact(&mut frame).await?;
    Ok(Some(frame))
}

async fn read_exact_or_eof<R: AsyncRead + Unpin>(
    reader: &mut R,
    buf: &mut [u8],
) -> io::Result<bool> {
    let mut rest = buf;
    let mut started = false;
    while !rest.is_empty() {
        let read = match reader.read(rest).await {
            Ok(0) if started => {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "the peer closed the connection inside a frame",
                ));
            }
            Ok(0) => return Ok(false),
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        started = true;
        rest = &mut rest[read..];
    }
    Ok(true)
}

pub(crate) enum Outgoing {
    Plain(BoxWrite),
    Noise {
        inner: BoxWrite,
        writer: NoiseWriter,
    },
}

impl Outgoing {
    pub(crate) async fn write_line(&mut self, line: &str) -> io::Result<()> {
        match self {
            Self::Plain(inner) => {
                inner.write_all(line.as_bytes()).await?;
                inner.flush().await
            }
            Self::Noise { inner, writer } => {
                let wire = writer.encrypt_message(line.as_bytes())?;
                inner.write_all(&wire).await?;
                inner.flush().await
            }
        }
    }

    pub(crate) async fn write_frame(&mut self, frame: &impl Serialize) -> io::Result<()> {
        let mut line = encode_line(frame)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.to_string()))?;
        line.push('\n');
        self.write_line(&line).await
    }
}
