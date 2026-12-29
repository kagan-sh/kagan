use std::{io, pin::Pin};

use kg_protocol::{FrameReader, NoiseAsyncReader, NoiseAsyncWriter, NoiseSession, encode_line};
use serde::Serialize;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};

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
            incoming: Incoming::Noise(NoiseAsyncReader::new(box_read(read), reader)),
            outgoing: Outgoing::Noise(NoiseAsyncWriter::new(box_write(write), writer)),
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
    Noise(NoiseAsyncReader<BoxRead>),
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

pub(crate) enum Outgoing {
    Plain(BoxWrite),
    Noise(NoiseAsyncWriter<BoxWrite>),
}

impl Outgoing {
    pub(crate) async fn write_line(&mut self, line: &str) -> io::Result<()> {
        match self {
            Self::Plain(inner) => {
                inner.write_all(line.as_bytes()).await?;
                inner.flush().await
            }
            Self::Noise(writer) => writer.write_line(line).await,
        }
    }

    pub(crate) async fn write_frame(&mut self, frame: &impl Serialize) -> io::Result<()> {
        match self {
            Self::Plain(inner) => {
                let mut line = encode_line(frame).map_err(|error| {
                    io::Error::new(io::ErrorKind::InvalidData, error.to_string())
                })?;
                line.push('\n');
                inner.write_all(line.as_bytes()).await?;
                inner.flush().await
            }
            Self::Noise(writer) => writer.write_frame(frame).await,
        }
    }
}
