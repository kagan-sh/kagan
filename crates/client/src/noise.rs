use std::{io, time::Duration};

use zeroize::Zeroizing;

use kg_domain::{OpError, OpResult};
use kg_protocol::{
    Capabilities, ClientFrame, ClientHello, ClientRole, DeviceScope, Domain, FrameReader,
    HostFrame, HostId, MAX_FRAME_BYTES, NoiseHandshake, NoiseReader, NoiseWriter, PROTOCOL_VERSION,
    PairingUri, ServerHello, SigningKeypair, VerifyingPubkey, decode_line, encode_line,
    redeem_payload,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadHalf, WriteHalf},
    net::{TcpSocket, TcpStream},
    sync::mpsc,
};

use crate::error::ClientError;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PairOutcome {
    pub host_id: String,
    pub device_id: String,
    pub scope: DeviceScope,
    pub endpoint: String,
}

#[derive(Debug)]
pub struct NoiseConfig {
    pub endpoint: String,
    pub host_key: VerifyingPubkey,
    pub device: SigningKeypair,
    pub client_name: String,
    pub connect_timeout: Duration,
    pub reconnect_delay: Duration,
    pub ping_interval: Duration,
    pub pong_timeout: Duration,
    pub request_timeout: Duration,
}

impl NoiseConfig {
    #[must_use]
    pub fn new(
        endpoint: impl Into<String>,
        device: SigningKeypair,
        host_key: VerifyingPubkey,
    ) -> Self {
        Self {
            endpoint: endpoint.into(),
            host_key,
            device,
            client_name: format!("kg-client/{}", env!("CARGO_PKG_VERSION")),
            connect_timeout: Duration::from_secs(5),
            reconnect_delay: Duration::from_millis(200),
            ping_interval: Duration::from_secs(15),
            pong_timeout: Duration::from_secs(5),
            request_timeout: Duration::from_secs(30),
        }
    }
}

#[derive(Clone)]
pub(crate) struct StoredConfig {
    pub(crate) endpoint: String,
    pub(crate) host_key: VerifyingPubkey,
    pub(crate) device_seed: Zeroizing<[u8; 32]>,
    pub(crate) client_name: String,
    pub(crate) connect_timeout: Duration,
    pub(crate) reconnect_delay: Duration,
    pub(crate) ping_interval: Duration,
    pub(crate) pong_timeout: Duration,
    pub(crate) request_timeout: Duration,
}

impl From<NoiseConfig> for StoredConfig {
    fn from(config: NoiseConfig) -> Self {
        let device_seed = Zeroizing::new(*config.device.seed());
        Self {
            endpoint: config.endpoint,
            host_key: config.host_key,
            device_seed,
            client_name: config.client_name,
            connect_timeout: config.connect_timeout,
            reconnect_delay: config.reconnect_delay,
            ping_interval: config.ping_interval,
            pong_timeout: config.pong_timeout,
            request_timeout: config.request_timeout,
        }
    }
}

pub(crate) enum ConnEvent {
    Frame(Box<HostFrame>),
    Closed(ClientError),
}

pub(crate) struct ConnectionParts {
    pub(crate) receiver: NoiseReceiver<ReadHalf<TcpStream>>,
    pub(crate) write: WriteHalf<TcpStream>,
    pub(crate) writer: NoiseWriter,
    pub(crate) handshake_hash: [u8; 32],
    pub(crate) host_id: HostId,
}

pub(crate) struct NoiseReceiver<R> {
    inner: R,
    noise: NoiseReader,
    frames: FrameReader,
    pending: Vec<u8>,
    offset: usize,
}

impl<R: AsyncRead + Unpin> NoiseReceiver<R> {
    fn new(inner: R, noise: NoiseReader) -> Self {
        Self {
            inner,
            noise,
            frames: FrameReader::new(MAX_FRAME_BYTES),
            pending: Vec::new(),
            offset: 0,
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

    pub(crate) async fn read_line(&mut self) -> io::Result<Option<String>> {
        loop {
            if self.offset >= self.pending.len() {
                let limit = self.frames.max_frame_bytes().saturating_add(2);
                match self.read_message(limit).await? {
                    None => return self.frames.take_line(&[]).map(|(_, line)| line),
                    Some(message) if message.is_empty() => continue,
                    Some(mut message) => {
                        if message.last() != Some(&b'\n') {
                            message.push(b'\n');
                        }
                        self.pending = message;
                        self.offset = 0;
                    }
                }
            }
            let (take, line) = self.frames.take_line(&self.pending[self.offset..])?;
            self.offset += take;
            if self.offset >= self.pending.len() {
                self.pending.clear();
                self.offset = 0;
            }
            if line.is_some() {
                return Ok(line);
            }
        }
    }
}

async fn read_wire_frame<R: AsyncRead + Unpin>(reader: &mut R) -> io::Result<Option<Vec<u8>>> {
    let mut prefix = [0u8; 2];
    if let Err(error) = reader.read_exact(&mut prefix).await {
        if error.kind() == io::ErrorKind::UnexpectedEof {
            return Ok(None);
        }
        return Err(error);
    }
    let mut frame = vec![0u8; usize::from(u16::from_be_bytes(prefix))];
    reader.read_exact(&mut frame).await?;
    Ok(Some(frame))
}

async fn write_wire_frame<W: AsyncWrite + Unpin>(writer: &mut W, frame: &[u8]) -> io::Result<()> {
    let len = u16::try_from(frame.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "noise frame is too large"))?;
    writer.write_all(&len.to_be_bytes()).await?;
    writer.write_all(frame).await?;
    writer.flush().await
}

fn frame_line(frame: &impl serde::Serialize) -> Result<String, ClientError> {
    let mut line = encode_line(frame)?;
    line.push('\n');
    Ok(line)
}

async fn write_noise_line<W: AsyncWrite + Unpin>(
    write: &mut W,
    writer: &mut NoiseWriter,
    line: &str,
) -> io::Result<()> {
    let wire = writer.encrypt_message(line.as_bytes())?;
    write.write_all(&wire).await?;
    write.flush().await
}

async fn connect_stream(endpoint: &str) -> io::Result<TcpStream> {
    let addrs: Vec<_> = tokio::net::lookup_host(endpoint).await?.collect();
    let mut last = None;
    for addr in addrs {
        let socket = match addr {
            std::net::SocketAddr::V4(_) => TcpSocket::new_v4(),
            std::net::SocketAddr::V6(_) => TcpSocket::new_v6(),
        };
        let socket = match socket {
            Ok(socket) => socket,
            Err(error) => {
                last = Some(error);
                continue;
            }
        };
        if let Err(error) = socket.set_keepalive(true) {
            last = Some(error);
            continue;
        }
        match socket.connect(addr).await {
            Ok(stream) => match stream.set_nodelay(true) {
                Ok(()) => return Ok(stream),
                Err(error) => last = Some(error),
            },
            Err(error) => last = Some(error),
        }
    }
    Err(last.unwrap_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "the endpoint resolved to no address",
        )
    }))
}

pub(crate) async fn pair_endpoint(
    uri: &PairingUri,
    device: &SigningKeypair,
    label: &str,
    endpoint: &str,
    timeout: Duration,
) -> Result<PairOutcome, ClientError> {
    tokio::time::timeout(timeout, async {
        let mut stream = connect_stream(endpoint).await?;
        let host_key = VerifyingPubkey::from_bytes(*uri.host_id.as_pubkey_bytes());
        let mut handshake = NoiseHandshake::connect_ik(device, &host_key)?;
        let first = handshake.write_message()?;
        write_wire_frame(&mut stream, &first).await?;
        let second = read_wire_frame(&mut stream).await?.ok_or_else(|| {
            ClientError::Io(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "the host closed during the noise handshake",
            ))
        })?;
        handshake.read_message(&second)?;
        let session = handshake.into_session()?;
        let handshake_hash = session.handshake_hash();
        let (mut reader, mut writer) = session.split();
        let device_id = device.verifying_key().device_id();
        let payload = redeem_payload(&handshake_hash, &uri.ticket, &device_id, label);
        let signature = kg_domain::hex::encode(&device.sign(Domain::PairRedeem, &payload));
        let mut line = encode_line(&ClientFrame::PairRedeem {
            id: 1,
            ticket: uri.ticket.clone(),
            device_id: device_id.to_string(),
            label: label.to_owned(),
            signature,
        })?;
        line.push('\n');
        let wire = writer.encrypt_message(line.as_bytes())?;
        stream.write_all(&wire).await?;
        stream.flush().await?;
        let reply = loop {
            let Some(frame) = read_wire_frame(&mut stream).await? else {
                return Err(ClientError::Io(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "the host closed during pairing",
                )));
            };
            if let Some(message) = reader.accept_frame(&frame, MAX_FRAME_BYTES)? {
                let text = String::from_utf8(message).map_err(|_| {
                    ClientError::Io(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "the pairing reply is not UTF-8",
                    ))
                })?;
                break decode_line::<HostFrame>(&text)?;
            }
        };
        match reply {
            HostFrame::PairRedeemed {
                id: 1,
                host_id,
                device_id: returned,
                scope,
            } => {
                if host_id != uri.host_id.to_string() {
                    return Err(ClientError::Io(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "the host answered with another host id",
                    )));
                }
                if returned != device_id.to_string() {
                    return Err(ClientError::Io(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "the host answered with another device id",
                    )));
                }
                Ok(PairOutcome {
                    host_id,
                    device_id: returned,
                    scope,
                    endpoint: endpoint.to_owned(),
                })
            }
            HostFrame::Reply { result, .. } => {
                let result: Result<Box<OpResult>, OpError> = result.into();
                Err(ClientError::Host(result.err().unwrap_or_else(|| {
                    OpError::Failed("pairing was refused".into())
                })))
            }
            _ => Err(ClientError::Io(io::Error::new(
                io::ErrorKind::InvalidData,
                "unexpected pairing reply",
            ))),
        }
    })
    .await
    .map_err(|_| ClientError::Timeout)?
}

pub(crate) async fn open_connection(config: &StoredConfig) -> Result<ConnectionParts, ClientError> {
    tokio::time::timeout(config.connect_timeout, async {
        let mut stream = connect_stream(&config.endpoint).await?;
        let device = SigningKeypair::from_seed(*config.device_seed);
        let mut handshake = NoiseHandshake::connect_ik(&device, &config.host_key)?;
        let first = handshake.write_message()?;
        write_wire_frame(&mut stream, &first).await?;
        let second = read_wire_frame(&mut stream).await?.ok_or_else(|| {
            ClientError::Io(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "the host closed during the noise handshake",
            ))
        })?;
        handshake.read_message(&second)?;
        let session = handshake.into_session()?;
        let handshake_hash = session.handshake_hash();
        let (noise_reader, mut noise_writer) = session.split();
        let (read_half, mut write_half) = tokio::io::split(stream);
        let mut receiver = NoiseReceiver::new(read_half, noise_reader);
        let hello = frame_line(&ClientHello {
            protocol: PROTOCOL_VERSION,
            role: ClientRole::Ui,
            token: None,
            client: config.client_name.clone(),
            capabilities: Capabilities {
                compact_grid: true,
                workspace_deltas: true,
            },
        })?;
        write_noise_line(&mut write_half, &mut noise_writer, &hello).await?;
        let line = receiver.read_line().await?.ok_or_else(|| {
            ClientError::Io(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "the host closed before hello",
            ))
        })?;
        let server: ServerHello = match decode_line(&line) {
            Ok(server) => server,
            Err(error) => {
                return match decode_line::<kg_domain::OpError>(&line) {
                    Ok(refused) => Err(ClientError::Host(refused)),
                    Err(_) => Err(ClientError::Protocol(error)),
                };
            }
        };
        if server.protocol != PROTOCOL_VERSION {
            return Err(ClientError::ProtocolVersion {
                found: server.protocol,
            });
        }
        let host_id = config.host_key.host_id();
        if server.host_id != host_id.to_string() {
            return Err(ClientError::HostMismatch);
        }
        Ok(ConnectionParts {
            receiver,
            write: write_half,
            writer: noise_writer,
            handshake_hash,
            host_id,
        })
    })
    .await
    .map_err(|_| ClientError::Timeout)?
}

pub(crate) async fn reader_task(
    mut receiver: NoiseReceiver<ReadHalf<TcpStream>>,
    events: mpsc::UnboundedSender<ConnEvent>,
) {
    loop {
        match receiver.read_line().await {
            Ok(Some(line)) => match decode_line::<HostFrame>(&line) {
                Ok(frame) => {
                    if events.send(ConnEvent::Frame(Box::new(frame))).is_err() {
                        return;
                    }
                }
                Err(error) => {
                    let _ = events.send(ConnEvent::Closed(ClientError::Protocol(error)));
                    return;
                }
            },
            Ok(None) => {
                let _ = events.send(ConnEvent::Closed(ClientError::Disconnected));
                return;
            }
            Err(error) => {
                let _ = events.send(ConnEvent::Closed(ClientError::Io(error)));
                return;
            }
        }
    }
}

pub(crate) async fn writer_task(
    mut write: WriteHalf<TcpStream>,
    mut writer: NoiseWriter,
    mut frames: mpsc::UnboundedReceiver<kg_protocol::ClientFrame>,
    events: mpsc::UnboundedSender<ConnEvent>,
) {
    while let Some(frame) = frames.recv().await {
        let line = match frame_line(&frame) {
            Ok(line) => line,
            Err(error) => {
                let _ = events.send(ConnEvent::Closed(error));
                return;
            }
        };
        if let Err(error) = write_noise_line(&mut write, &mut writer, &line).await {
            let _ = events.send(ConnEvent::Closed(ClientError::Io(error)));
            return;
        }
    }
}
