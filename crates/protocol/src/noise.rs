use std::fmt;
use std::io::{self, Read, Write};

use serde::Serialize;
use snow::{Builder, HandshakeState};
use zeroize::Zeroizing;

use crate::MAX_FRAME_BYTES;
use crate::crypto::{Domain, SigningKeypair, VerifyingPubkey};
use crate::{FrameReader, encode_line};

#[cfg(feature = "tokio")]
mod async_io;
mod cipher;
use cipher::CipherState;

#[cfg(feature = "tokio")]
pub use async_io::{
    NoiseAsyncReader, NoiseAsyncWriter, accept_noise_async, connect_ik_async, read_handshake_frame,
    write_handshake_frame,
};

const IK_PATTERN: &str = "Noise_IK_25519_ChaChaPoly_SHA256";
const XX_PATTERN: &str = "Noise_XX_25519_ChaChaPoly_SHA256";
const MAX_CHUNK_BYTES: usize = 65_000;
const TAG_BYTES: usize = 16;
const FLAG_FINAL: u8 = 0x00;
const FLAG_MORE: u8 = 0x01;
const FLAG_REKEY: u8 = 0x02;
const REKEY_BYTE_LIMIT: u64 = 1 << 30;

fn noise_error(error: &snow::Error) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error.to_string())
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn build_state(
    pattern: &str,
    prologue: &[u8],
    local_private: &[u8; 32],
    remote_public: Option<&[u8; 32]>,
    initiator: bool,
) -> io::Result<HandshakeState> {
    let mut builder = Builder::new(pattern.parse().map_err(|error| noise_error(&error))?)
        .local_private_key(local_private)
        .map_err(|error| noise_error(&error))?
        .prologue(prologue)
        .map_err(|error| noise_error(&error))?;
    if let Some(remote) = remote_public {
        builder = builder
            .remote_public_key(remote)
            .map_err(|error| noise_error(&error))?;
    }
    if initiator {
        builder
            .build_initiator()
            .map_err(|error| noise_error(&error))
    } else {
        builder
            .build_responder()
            .map_err(|error| noise_error(&error))
    }
}

fn eof(filled: usize) -> io::Result<bool> {
    if filled == 0 {
        return Ok(false);
    }
    Err(io::Error::new(
        io::ErrorKind::UnexpectedEof,
        "the peer closed the connection inside a frame",
    ))
}

fn read_exact_or_eof(stream: &mut impl Read, buf: &mut [u8]) -> io::Result<bool> {
    let mut filled = 0;
    while filled < buf.len() {
        let read = match stream.read(&mut buf[filled..]) {
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        if read == 0 {
            return eof(filled);
        }
        filled += read;
    }
    Ok(true)
}

fn write_frame(stream: &mut impl Write, frame: &[u8]) -> io::Result<()> {
    let len = u16::try_from(frame.len()).map_err(|_| invalid("noise frame is too large"))?;
    stream.write_all(&len.to_be_bytes())?;
    stream.write_all(frame)
}

fn read_frame(stream: &mut impl Read) -> io::Result<Option<Vec<u8>>> {
    let mut prefix = [0u8; 2];
    if !read_exact_or_eof(stream, &mut prefix)? {
        return Ok(None);
    }
    let mut frame = vec![0u8; usize::from(u16::from_be_bytes(prefix))];
    stream.read_exact(&mut frame)?;
    Ok(Some(frame))
}

#[derive(Default)]
struct LineState {
    pending: Vec<u8>,
    offset: usize,
}

impl LineState {
    fn needs_message(&self) -> bool {
        self.offset >= self.pending.len()
    }

    fn push(&mut self, mut message: Vec<u8>) -> bool {
        if message.is_empty() {
            return false;
        }
        if message.last() != Some(&b'\n') {
            message.push(b'\n');
        }
        self.pending = message;
        self.offset = 0;
        true
    }

    fn next_line(&mut self, frames: &mut FrameReader) -> io::Result<Option<String>> {
        let (take, line) = frames.take_line(&self.pending[self.offset..])?;
        self.offset += take;
        if self.offset >= self.pending.len() {
            self.pending.clear();
            self.offset = 0;
        }
        Ok(line)
    }

    fn finish(frames: &mut FrameReader) -> io::Result<Option<String>> {
        frames.take_line(&[]).map(|(_, line)| line)
    }
}

fn frame_line(frame: &impl Serialize) -> io::Result<String> {
    let mut line = encode_line(frame)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.to_string()))?;
    line.push('\n');
    Ok(line)
}

fn write_handshake(stream: &mut impl Write, state: &mut NoiseHandshake) -> io::Result<()> {
    let message = state.write_message()?;
    write_frame(stream, &message)?;
    stream.flush()
}

fn read_handshake(stream: &mut impl Read, state: &mut NoiseHandshake) -> io::Result<()> {
    let ciphertext = read_frame(stream)?.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "the peer closed the connection during the handshake",
        )
    })?;
    state.read_message(&ciphertext)
}

fn session_of(state: &mut HandshakeState) -> io::Result<NoiseSession> {
    if !state.is_handshake_finished() {
        return Err(invalid("the noise handshake is not finished"));
    }
    let handshake_hash: [u8; 32] = state
        .get_handshake_hash()
        .try_into()
        .map_err(|_| invalid("unexpected handshake hash length"))?;
    let remote_static = match state.get_remote_static() {
        Some(bytes) => Some(
            bytes
                .try_into()
                .map_err(|_| invalid("unexpected static key length"))?,
        ),
        None => None,
    };
    let (initiator_egress, responder_egress) = state.dangerously_get_raw_split();
    let initiator_egress = Zeroizing::new(initiator_egress);
    let responder_egress = Zeroizing::new(responder_egress);
    let (incoming, outgoing) = if state.is_initiator() {
        (responder_egress, initiator_egress)
    } else {
        (initiator_egress, responder_egress)
    };
    Ok(NoiseSession {
        handshake_hash,
        remote_static,
        incoming: CipherState::new(incoming),
        outgoing: CipherState::new(outgoing),
    })
}

pub struct NoiseHandshake {
    state: HandshakeState,
}

impl fmt::Debug for NoiseHandshake {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NoiseHandshake").finish_non_exhaustive()
    }
}

impl NoiseHandshake {
    /// # Errors
    /// Returns an I/O error when the local key or remote key is invalid.
    pub fn connect_ik(local: &SigningKeypair, remote: &VerifyingPubkey) -> io::Result<Self> {
        let private = Zeroizing::new(local.x25519_private_bytes());
        let public = remote
            .x25519_public_bytes()
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        Ok(Self {
            state: build_state(
                IK_PATTERN,
                Domain::NoiseIk.prefix(),
                &private,
                Some(&public),
                true,
            )?,
        })
    }

    /// # Errors
    /// Returns an I/O error when the local key is invalid.
    pub fn accept_ik(local: &SigningKeypair) -> io::Result<Self> {
        let private = Zeroizing::new(local.x25519_private_bytes());
        Ok(Self {
            state: build_state(IK_PATTERN, Domain::NoiseIk.prefix(), &private, None, false)?,
        })
    }

    /// # Errors
    /// Returns an I/O error when the local key is invalid.
    pub fn connect_xx(local: &SigningKeypair) -> io::Result<Self> {
        let private = Zeroizing::new(local.x25519_private_bytes());
        Ok(Self {
            state: build_state(XX_PATTERN, Domain::NoiseXx.prefix(), &private, None, true)?,
        })
    }

    /// # Errors
    /// Returns an I/O error when the local key is invalid.
    pub fn accept_xx(local: &SigningKeypair) -> io::Result<Self> {
        let private = Zeroizing::new(local.x25519_private_bytes());
        Ok(Self {
            state: build_state(XX_PATTERN, Domain::NoiseXx.prefix(), &private, None, false)?,
        })
    }

    /// # Errors
    /// Returns an I/O error when the handshake message cannot be encoded.
    pub fn write_message(&mut self) -> io::Result<Vec<u8>> {
        let mut message = vec![0u8; 4096];
        let len = self
            .state
            .write_message(&[], &mut message)
            .map_err(|error| noise_error(&error))?;
        message.truncate(len);
        Ok(message)
    }

    /// # Errors
    /// Returns an I/O error when the handshake message fails authentication or is malformed.
    pub fn read_message(&mut self, ciphertext: &[u8]) -> io::Result<()> {
        let mut payload = vec![0u8; ciphertext.len()];
        self.state
            .read_message(ciphertext, &mut payload)
            .map_err(|error| noise_error(&error))?;
        Ok(())
    }

    /// # Errors
    /// Returns an I/O error when the handshake is not complete.
    pub fn into_session(mut self) -> io::Result<NoiseSession> {
        session_of(&mut self.state)
    }
}

pub struct NoiseSession {
    handshake_hash: [u8; 32],
    remote_static: Option<[u8; 32]>,
    incoming: CipherState,
    outgoing: CipherState,
}

impl fmt::Debug for NoiseSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NoiseSession")
            .field("handshake_hash", &self.handshake_hash)
            .field("remote_static", &self.remote_static)
            .finish_non_exhaustive()
    }
}

impl NoiseSession {
    #[must_use]
    pub fn handshake_hash(&self) -> [u8; 32] {
        self.handshake_hash
    }

    #[must_use]
    pub fn remote_static(&self) -> Option<[u8; 32]> {
        self.remote_static
    }

    #[must_use]
    pub fn split(self) -> (NoiseReader, NoiseWriter) {
        (
            NoiseReader {
                cipher: self.incoming,
                message: Vec::new(),
                reading: false,
                rekeyed_this_step: false,
            },
            NoiseWriter {
                cipher: self.outgoing,
                bytes_written: 0,
            },
        )
    }
}

pub struct NoiseReader {
    cipher: CipherState,
    message: Vec<u8>,
    reading: bool,
    rekeyed_this_step: bool,
}

impl fmt::Debug for NoiseReader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NoiseReader").finish_non_exhaustive()
    }
}

impl NoiseReader {
    /// # Errors
    /// Returns an I/O error when the frame is malformed, unauthenticated, or the message exceeds
    /// `max_bytes`.
    pub fn accept_frame(
        &mut self,
        ciphertext: &[u8],
        max_bytes: usize,
    ) -> io::Result<Option<Vec<u8>>> {
        if ciphertext.len() < TAG_BYTES + 1 {
            return Err(invalid("noise frame is too short"));
        }
        let plain = self.cipher.decrypt(ciphertext)?;
        let Some((&flag, payload)) = plain.split_first() else {
            return Err(invalid("noise frame has no header"));
        };
        match flag {
            FLAG_REKEY if payload.is_empty() => {
                if self.rekeyed_this_step {
                    return Err(invalid("consecutive noise rekey frames"));
                }
                self.rekeyed_this_step = true;
                self.cipher.rekey()?;
                Ok(None)
            }
            FLAG_MORE if payload.is_empty() => Err(invalid("empty noise continuation frame")),
            FLAG_FINAL | FLAG_MORE => {
                if self.message.len().saturating_add(payload.len()) > max_bytes {
                    return Err(invalid("message is over the size limit"));
                }
                self.rekeyed_this_step = false;
                self.message.extend_from_slice(payload);
                if flag == FLAG_FINAL {
                    self.reading = false;
                    return Ok(Some(std::mem::take(&mut self.message)));
                }
                self.reading = true;
                Ok(None)
            }
            _ => Err(invalid("unknown noise frame flag")),
        }
    }

    /// # Errors
    /// Returns an I/O error when the peer closed the connection inside a message.
    pub fn eof(&mut self) -> io::Result<Option<Vec<u8>>> {
        if self.reading {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "the peer closed the connection inside a message",
            ));
        }
        Ok(None)
    }
}

pub struct NoiseWriter {
    cipher: CipherState,
    bytes_written: u64,
}

impl fmt::Debug for NoiseWriter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NoiseWriter").finish_non_exhaustive()
    }
}

impl NoiseWriter {
    /// # Errors
    /// Returns an I/O error when a chunk cannot be encrypted.
    pub fn encrypt_message(&mut self, payload: &[u8]) -> io::Result<Vec<u8>> {
        let mut wire = Vec::new();
        let mut chunks = payload.chunks(MAX_CHUNK_BYTES).peekable();
        let mut wrote = false;
        while let Some(chunk) = chunks.next() {
            let flag = if chunks.peek().is_some() {
                FLAG_MORE
            } else {
                FLAG_FINAL
            };
            self.write_chunk(&mut wire, flag, chunk)?;
            wrote = true;
        }
        if !wrote {
            self.write_chunk(&mut wire, FLAG_FINAL, &[])?;
        }
        Ok(wire)
    }

    fn write_chunk(&mut self, wire: &mut Vec<u8>, flag: u8, chunk: &[u8]) -> io::Result<()> {
        let mut plain = Vec::with_capacity(chunk.len().saturating_add(1));
        plain.push(flag);
        plain.extend_from_slice(chunk);
        let ciphertext = self.cipher.encrypt(&plain)?;
        push_frame(wire, &ciphertext)?;
        self.bytes_written = self
            .bytes_written
            .saturating_add(u64::try_from(ciphertext.len()).unwrap_or(u64::MAX));
        if self.bytes_written >= REKEY_BYTE_LIMIT {
            self.send_rekey(wire)?;
        }
        Ok(())
    }

    /// Sends an explicit rekey frame and advances the key, returning the wire bytes.
    /// # Errors
    /// Returns an I/O error when the rekey frame cannot be encrypted.
    pub fn rekey(&mut self) -> io::Result<Vec<u8>> {
        let mut wire = Vec::new();
        self.send_rekey(&mut wire)?;
        Ok(wire)
    }

    fn send_rekey(&mut self, wire: &mut Vec<u8>) -> io::Result<()> {
        let ciphertext = self.cipher.encrypt(&[FLAG_REKEY])?;
        push_frame(wire, &ciphertext)?;
        self.cipher.rekey()?;
        self.bytes_written = 0;
        Ok(())
    }
}

fn push_frame(wire: &mut Vec<u8>, frame: &[u8]) -> io::Result<()> {
    let len = u16::try_from(frame.len()).map_err(|_| invalid("noise frame is too large"))?;
    wire.extend_from_slice(&len.to_be_bytes());
    wire.extend_from_slice(frame);
    Ok(())
}

pub struct NoiseStream<S> {
    stream: S,
    reader: NoiseReader,
    writer: NoiseWriter,
    lines: LineState,
    frames: FrameReader,
    handshake_hash: [u8; 32],
    remote_static: Option<[u8; 32]>,
}

impl<S> fmt::Debug for NoiseStream<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NoiseStream")
            .field("handshake_hash", &self.handshake_hash)
            .field("remote_static", &self.remote_static)
            .finish_non_exhaustive()
    }
}

fn finish<S>(stream: S, session: NoiseSession) -> NoiseStream<S> {
    let handshake_hash = session.handshake_hash;
    let remote_static = session.remote_static;
    let (reader, writer) = session.split();
    NoiseStream {
        stream,
        reader,
        writer,
        lines: LineState::default(),
        frames: FrameReader::new(MAX_FRAME_BYTES),
        handshake_hash,
        remote_static,
    }
}

impl<S: Read + Write> NoiseStream<S> {
    /// # Errors
    /// Returns an I/O error when the handshake message cannot be written, read, or verified.
    pub fn connect_ik(
        mut stream: S,
        local: &SigningKeypair,
        remote: &VerifyingPubkey,
    ) -> io::Result<Self> {
        let mut state = NoiseHandshake::connect_ik(local, remote)?;
        write_handshake(&mut stream, &mut state)?;
        read_handshake(&mut stream, &mut state)?;
        Ok(finish(stream, state.into_session()?))
    }

    /// # Errors
    /// Returns an I/O error when the handshake message cannot be read, written, or verified.
    pub fn accept_ik(mut stream: S, local: &SigningKeypair) -> io::Result<Self> {
        let mut state = NoiseHandshake::accept_ik(local)?;
        read_handshake(&mut stream, &mut state)?;
        write_handshake(&mut stream, &mut state)?;
        Ok(finish(stream, state.into_session()?))
    }

    /// # Errors
    /// Returns an I/O error when the handshake message cannot be written, read, or verified.
    pub fn connect_xx(mut stream: S, local: &SigningKeypair) -> io::Result<Self> {
        let mut state = NoiseHandshake::connect_xx(local)?;
        write_handshake(&mut stream, &mut state)?;
        read_handshake(&mut stream, &mut state)?;
        write_handshake(&mut stream, &mut state)?;
        Ok(finish(stream, state.into_session()?))
    }

    /// # Errors
    /// Returns an I/O error when the handshake message cannot be read, written, or verified.
    pub fn accept_xx(mut stream: S, local: &SigningKeypair) -> io::Result<Self> {
        let mut state = NoiseHandshake::accept_xx(local)?;
        read_handshake(&mut stream, &mut state)?;
        write_handshake(&mut stream, &mut state)?;
        read_handshake(&mut stream, &mut state)?;
        Ok(finish(stream, state.into_session()?))
    }

    #[must_use]
    pub fn handshake_hash(&self) -> [u8; 32] {
        self.handshake_hash
    }

    #[must_use]
    pub fn remote_static(&self) -> Option<[u8; 32]> {
        self.remote_static
    }

    /// # Errors
    /// Returns an I/O error when reading or decrypting fails or the message exceeds `max_bytes`.
    pub fn read_message(&mut self, max_bytes: usize) -> io::Result<Option<Vec<u8>>> {
        loop {
            let Some(ciphertext) = read_frame(&mut self.stream)? else {
                return self.reader.eof();
            };
            if let Some(message) = self.reader.accept_frame(&ciphertext, max_bytes)? {
                return Ok(Some(message));
            }
        }
    }

    /// # Errors
    /// Returns an I/O error when encrypting or writing a frame fails.
    pub fn write_message(&mut self, payload: &[u8]) -> io::Result<()> {
        let wire = self.writer.encrypt_message(payload)?;
        self.stream.write_all(&wire)?;
        self.stream.flush()
    }

    /// # Errors
    /// Returns an I/O error when encoding, encrypting, or writing the frame fails.
    pub fn write_frame_line(&mut self, frame: &impl Serialize) -> io::Result<()> {
        let line = frame_line(frame)?;
        self.write_message(line.as_bytes())
    }

    /// # Errors
    /// Returns an I/O error when reading or decrypting fails or the line is not UTF-8.
    pub fn read_frame_line(&mut self) -> io::Result<Option<String>> {
        loop {
            if self.lines.needs_message() {
                let limit = self.frames.max_frame_bytes().saturating_add(2);
                let Some(message) = self.read_message(limit)? else {
                    return LineState::finish(&mut self.frames);
                };
                if !self.lines.push(message) {
                    continue;
                }
            }
            if let Some(line) = self.lines.next_line(&mut self.frames)? {
                return Ok(Some(line));
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn write_empty_continuation(&mut self) -> io::Result<()> {
        let mut wire = Vec::new();
        self.writer.write_chunk(&mut wire, FLAG_MORE, &[])?;
        self.stream.write_all(&wire)
    }
}
