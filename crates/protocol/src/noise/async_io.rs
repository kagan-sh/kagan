use std::fmt;
use std::io;

use serde::Serialize;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use super::{
    LineState, NoiseHandshake, NoiseReader, NoiseSession, NoiseWriter, eof, frame_line, invalid,
};
use crate::{FrameReader, SigningKeypair, VerifyingPubkey};

const IK_FIRST_MESSAGES: [u16; 2] = [80, 96];
const XX_FIRST_MESSAGE: u16 = 32;

pub struct NoiseAsyncReader<R> {
    inner: R,
    noise: NoiseReader,
    lines: LineState,
}

impl<R> fmt::Debug for NoiseAsyncReader<R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NoiseAsyncReader").finish_non_exhaustive()
    }
}

impl<R: AsyncRead + Unpin> NoiseAsyncReader<R> {
    /// Builds a reader over an encrypted stream half.
    #[must_use]
    pub fn new(inner: R, noise: NoiseReader) -> Self {
        Self {
            inner,
            noise,
            lines: LineState::default(),
        }
    }

    /// # Errors
    /// Returns an I/O error when reading or decrypting fails or the frame is not UTF-8.
    pub async fn read_line(&mut self, frames: &mut FrameReader) -> io::Result<Option<String>> {
        loop {
            if self.lines.needs_message() {
                let limit = frames.max_frame_bytes().saturating_add(2);
                let Some(message) = self.read_message(limit).await? else {
                    return LineState::finish(frames);
                };
                if !self.lines.push(message) {
                    continue;
                }
            }
            if let Some(line) = self.lines.next_line(frames)? {
                return Ok(Some(line));
            }
        }
    }

    async fn read_message(&mut self, max_bytes: usize) -> io::Result<Option<Vec<u8>>> {
        loop {
            let Some(frame) = read_wire_frame(&mut self.inner).await? else {
                return self.noise.eof();
            };
            if let Some(message) = self.noise.accept_frame(&frame, max_bytes)? {
                return Ok(Some(message));
            }
        }
    }
}

pub struct NoiseAsyncWriter<W> {
    inner: W,
    noise: NoiseWriter,
}

impl<W> fmt::Debug for NoiseAsyncWriter<W> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NoiseAsyncWriter").finish_non_exhaustive()
    }
}

impl<W: AsyncWrite + Unpin> NoiseAsyncWriter<W> {
    /// Builds a writer over an encrypted stream half.
    #[must_use]
    pub fn new(inner: W, noise: NoiseWriter) -> Self {
        Self { inner, noise }
    }

    /// # Errors
    /// Returns an I/O error when encrypting or writing a frame fails.
    pub async fn write_line(&mut self, line: &str) -> io::Result<()> {
        let wire = self.noise.encrypt_message(line.as_bytes())?;
        self.inner.write_all(&wire).await?;
        self.inner.flush().await
    }

    /// # Errors
    /// Returns an I/O error when encoding, encrypting, or writing the frame fails.
    pub async fn write_frame(&mut self, frame: &impl Serialize) -> io::Result<()> {
        let line = frame_line(frame)?;
        self.write_line(&line).await
    }
}

/// # Errors
/// Returns an I/O error when the handshake frame cannot be written.
pub async fn write_handshake_frame<W: AsyncWrite + Unpin>(
    writer: &mut W,
    frame: &[u8],
) -> io::Result<()> {
    write_wire_frame(writer, frame).await
}

/// # Errors
/// Returns an I/O error when the handshake frame cannot be read.
pub async fn read_handshake_frame<R: AsyncRead + Unpin>(
    reader: &mut R,
) -> io::Result<Option<Vec<u8>>> {
    read_wire_frame(reader).await
}

/// # Errors
/// Returns an I/O error when the handshake message cannot be written, read, or verified.
pub async fn connect_ik_async<S>(
    stream: &mut S,
    local: &SigningKeypair,
    remote: &VerifyingPubkey,
) -> io::Result<NoiseSession>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let mut handshake = NoiseHandshake::connect_ik(local, remote)?;
    let first = handshake.write_message()?;
    write_handshake_frame(stream, &first).await?;
    let second = read_handshake_frame(stream).await?.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "the host closed during the noise handshake",
        )
    })?;
    handshake.read_message(&second)?;
    handshake.into_session()
}

/// # Errors
/// Returns an I/O error when the handshake cannot be read, written, or verified.
pub async fn accept_noise_async<S>(
    stream: &mut S,
    local: &SigningKeypair,
    allow_xx: bool,
) -> io::Result<(NoiseSession, bool)>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let first = read_handshake_frame(stream).await?.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "the peer closed before the noise handshake",
        )
    })?;
    let len = u16::try_from(first.len()).map_err(|_| invalid("noise frame is too large"))?;
    let ik = if IK_FIRST_MESSAGES.contains(&len) {
        true
    } else if len == XX_FIRST_MESSAGE {
        if !allow_xx {
            return Err(invalid(
                "non-loopback listeners require a noise ik handshake",
            ));
        }
        false
    } else {
        return Err(invalid("the peer did not start a noise handshake"));
    };
    let mut handshake = if ik {
        NoiseHandshake::accept_ik(local)?
    } else {
        NoiseHandshake::accept_xx(local)?
    };
    handshake.read_message(&first)?;
    let second = handshake.write_message()?;
    write_handshake_frame(stream, &second).await?;
    if !ik {
        let third = read_handshake_frame(stream).await?.ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "the peer closed during the noise handshake",
            )
        })?;
        handshake.read_message(&third)?;
    }
    Ok((handshake.into_session()?, ik))
}

async fn read_exact_or_eof<R: AsyncRead + Unpin>(
    reader: &mut R,
    buf: &mut [u8],
) -> io::Result<bool> {
    let mut filled = 0;
    while filled < buf.len() {
        match reader.read(&mut buf[filled..]).await {
            Ok(0) => return eof(filled),
            Ok(read) => filled += read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(true)
}

async fn read_wire_frame<R: AsyncRead + Unpin>(reader: &mut R) -> io::Result<Option<Vec<u8>>> {
    let mut prefix = [0u8; 2];
    if !read_exact_or_eof(reader, &mut prefix).await? {
        return Ok(None);
    }
    let mut frame = vec![0u8; usize::from(u16::from_be_bytes(prefix))];
    reader.read_exact(&mut frame).await?;
    Ok(Some(frame))
}

async fn write_wire_frame<W: AsyncWrite + Unpin>(writer: &mut W, frame: &[u8]) -> io::Result<()> {
    let len = u16::try_from(frame.len()).map_err(|_| invalid("noise frame is too large"))?;
    writer.write_all(&len.to_be_bytes()).await?;
    writer.write_all(frame).await?;
    writer.flush().await
}
