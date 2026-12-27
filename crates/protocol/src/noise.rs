use std::fmt;
use std::io::{self, Read, Write};

use serde::Serialize;
use snow::{Builder, HandshakeState, TransportState};

use crate::MAX_FRAME_BYTES;
use crate::crypto::{Domain, SigningKeypair, VerifyingPubkey};
use crate::encode_line;

const IK_PATTERN: &str = "Noise_IK_25519_ChaChaPoly_SHA256";
const XX_PATTERN: &str = "Noise_XX_25519_ChaChaPoly_SHA256";
const MAX_CHUNK_BYTES: usize = 65_000;
const TAG_BYTES: usize = 16;
const FLAG_FINAL: u8 = 0x00;
const FLAG_MORE: u8 = 0x01;
const FLAG_REKEY: u8 = 0x02;
const REKEY_BYTE_LIMIT: u64 = 1 << 30;

pub struct NoiseStream<S> {
    stream: S,
    transport: TransportState,
    handshake_hash: [u8; 32],
    remote_static: Option<[u8; 32]>,
    bytes_written: u64,
}

impl<S> fmt::Debug for NoiseStream<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NoiseStream")
            .field("handshake_hash", &self.handshake_hash)
            .field("remote_static", &self.remote_static)
            .finish_non_exhaustive()
    }
}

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

fn read_exact_or_eof(stream: &mut impl Read, buf: &mut [u8]) -> io::Result<bool> {
    let mut filled = 0;
    while filled < buf.len() {
        match stream.read(&mut buf[filled..]) {
            Ok(0) if filled == 0 => return Ok(false),
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "the peer closed the connection inside a frame",
                ));
            }
            Ok(read) => filled += read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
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

fn write_handshake(stream: &mut impl Write, state: &mut HandshakeState) -> io::Result<()> {
    let mut message = vec![0u8; 4096];
    let len = state
        .write_message(&[], &mut message)
        .map_err(|error| noise_error(&error))?;
    write_frame(stream, &message[..len])?;
    stream.flush()
}

fn read_handshake(stream: &mut impl Read, state: &mut HandshakeState) -> io::Result<()> {
    let ciphertext = read_frame(stream)?.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "the peer closed the connection during the handshake",
        )
    })?;
    let mut payload = vec![0u8; ciphertext.len()];
    state
        .read_message(&ciphertext, &mut payload)
        .map_err(|error| noise_error(&error))?;
    Ok(())
}

fn finish<S>(stream: S, handshake: HandshakeState) -> io::Result<NoiseStream<S>> {
    let handshake_hash: [u8; 32] = handshake
        .get_handshake_hash()
        .try_into()
        .map_err(|_| invalid("unexpected handshake hash length"))?;
    let remote_static = match handshake.get_remote_static() {
        Some(bytes) => Some(
            bytes
                .try_into()
                .map_err(|_| invalid("unexpected static key length"))?,
        ),
        None => None,
    };
    let transport = handshake
        .into_transport_mode()
        .map_err(|error| noise_error(&error))?;
    Ok(NoiseStream {
        stream,
        transport,
        handshake_hash,
        remote_static,
        bytes_written: 0,
    })
}

impl<S: Read + Write> NoiseStream<S> {
    /// # Errors
    /// Returns an I/O error when the handshake message cannot be written, read, or verified.
    pub fn connect_ik(
        mut stream: S,
        local: &SigningKeypair,
        remote: &VerifyingPubkey,
    ) -> io::Result<Self> {
        let private = local.x25519_private_bytes();
        let public = remote
            .x25519_public_bytes()
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        let mut state = build_state(
            IK_PATTERN,
            Domain::NoiseIk.prefix(),
            &private,
            Some(&public),
            true,
        )?;
        write_handshake(&mut stream, &mut state)?;
        read_handshake(&mut stream, &mut state)?;
        finish(stream, state)
    }

    /// # Errors
    /// Returns an I/O error when the handshake message cannot be read, written, or verified.
    pub fn accept_ik(mut stream: S, local: &SigningKeypair) -> io::Result<Self> {
        let private = local.x25519_private_bytes();
        let mut state = build_state(IK_PATTERN, Domain::NoiseIk.prefix(), &private, None, false)?;
        read_handshake(&mut stream, &mut state)?;
        write_handshake(&mut stream, &mut state)?;
        finish(stream, state)
    }

    /// # Errors
    /// Returns an I/O error when the handshake message cannot be written, read, or verified.
    pub fn connect_xx(mut stream: S, local: &SigningKeypair) -> io::Result<Self> {
        let private = local.x25519_private_bytes();
        let mut state = build_state(XX_PATTERN, Domain::NoiseXx.prefix(), &private, None, true)?;
        write_handshake(&mut stream, &mut state)?;
        read_handshake(&mut stream, &mut state)?;
        write_handshake(&mut stream, &mut state)?;
        finish(stream, state)
    }

    /// # Errors
    /// Returns an I/O error when the handshake message cannot be read, written, or verified.
    pub fn accept_xx(mut stream: S, local: &SigningKeypair) -> io::Result<Self> {
        let private = local.x25519_private_bytes();
        let mut state = build_state(XX_PATTERN, Domain::NoiseXx.prefix(), &private, None, false)?;
        read_handshake(&mut stream, &mut state)?;
        write_handshake(&mut stream, &mut state)?;
        read_handshake(&mut stream, &mut state)?;
        finish(stream, state)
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
        let mut message = Vec::new();
        let mut reading = false;
        let mut rekeyed_this_step = false;
        loop {
            let Some(ciphertext) = read_frame(&mut self.stream)? else {
                if !reading {
                    return Ok(None);
                }
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "the peer closed the connection inside a message",
                ));
            };
            if ciphertext.len() < TAG_BYTES + 1 {
                return Err(invalid("noise frame is too short"));
            }
            let mut plain = vec![0u8; ciphertext.len()];
            let len = self
                .transport
                .read_message(&ciphertext, &mut plain)
                .map_err(|error| noise_error(&error))?;
            plain.truncate(len);
            let Some((&flag, payload)) = plain.split_first() else {
                return Err(invalid("noise frame has no header"));
            };
            match flag {
                FLAG_REKEY if payload.is_empty() => {
                    if rekeyed_this_step {
                        return Err(invalid("consecutive noise rekey frames"));
                    }
                    rekeyed_this_step = true;
                    self.transport.rekey_incoming();
                }
                FLAG_MORE if payload.is_empty() => {
                    return Err(invalid("empty noise continuation frame"));
                }
                FLAG_FINAL | FLAG_MORE => {
                    if message.len().saturating_add(payload.len()) > max_bytes {
                        return Err(invalid("message is over the size limit"));
                    }
                    rekeyed_this_step = false;
                    message.extend_from_slice(payload);
                    if flag == FLAG_FINAL {
                        return Ok(Some(message));
                    }
                    reading = true;
                }
                _ => return Err(invalid("unknown noise frame flag")),
            }
        }
    }

    /// # Errors
    /// Returns an I/O error when encrypting or writing a frame fails.
    pub fn write_message(&mut self, payload: &[u8]) -> io::Result<()> {
        let mut chunks = payload.chunks(MAX_CHUNK_BYTES).peekable();
        let mut wrote = false;
        while let Some(chunk) = chunks.next() {
            let flag = if chunks.peek().is_some() {
                FLAG_MORE
            } else {
                FLAG_FINAL
            };
            self.write_chunk(flag, chunk)?;
            wrote = true;
        }
        if !wrote {
            self.write_chunk(FLAG_FINAL, &[])?;
        }
        self.stream.flush()
    }

    /// # Errors
    /// Returns an I/O error when writing the rekey signal fails.
    pub fn rekey(&mut self) -> io::Result<()> {
        self.send_rekey()?;
        self.stream.flush()
    }

    /// # Errors
    /// Returns an I/O error when encoding, encrypting, or writing the frame fails.
    pub fn write_frame_line(&mut self, frame: &impl Serialize) -> io::Result<()> {
        let line = encode_line(frame)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.to_string()))?;
        self.write_message(line.as_bytes())
    }

    /// # Errors
    /// Returns an I/O error when reading or decrypting fails or the line is not UTF-8.
    pub fn read_frame_line(&mut self) -> io::Result<Option<String>> {
        let Some(bytes) = self.read_message(MAX_FRAME_BYTES.saturating_add(2))? else {
            return Ok(None);
        };
        String::from_utf8(bytes)
            .map(Some)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }

    #[cfg(test)]
    pub(crate) fn write_empty_continuation(&mut self) -> io::Result<()> {
        self.write_chunk(FLAG_MORE, &[])
    }

    fn write_chunk(&mut self, flag: u8, chunk: &[u8]) -> io::Result<()> {
        let mut plain = Vec::with_capacity(chunk.len().saturating_add(1));
        plain.push(flag);
        plain.extend_from_slice(chunk);
        let mut ciphertext = vec![0u8; plain.len().saturating_add(TAG_BYTES)];
        let len = self
            .transport
            .write_message(&plain, &mut ciphertext)
            .map_err(|error| noise_error(&error))?;
        ciphertext.truncate(len);
        write_frame(&mut self.stream, &ciphertext)?;
        self.bytes_written = self
            .bytes_written
            .saturating_add(u64::try_from(len).unwrap_or(u64::MAX));
        if self.bytes_written >= REKEY_BYTE_LIMIT {
            self.send_rekey()?;
        }
        Ok(())
    }

    fn send_rekey(&mut self) -> io::Result<()> {
        let mut ciphertext = vec![0u8; TAG_BYTES + 1];
        let len = self
            .transport
            .write_message(&[FLAG_REKEY], &mut ciphertext)
            .map_err(|error| noise_error(&error))?;
        ciphertext.truncate(len);
        write_frame(&mut self.stream, &ciphertext)?;
        self.transport.rekey_outgoing();
        self.bytes_written = 0;
        Ok(())
    }
}
