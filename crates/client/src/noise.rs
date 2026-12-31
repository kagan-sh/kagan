use std::{io, time::Duration};

use zeroize::Zeroizing;

use kg_domain::{OpError, OpResult};
use kg_protocol::{
    Capabilities, ClientFrame, ClientHello, ClientRole, DeviceScope, Domain, FrameReader,
    HostFrame, HostId, MAX_FRAME_BYTES, NoiseAsyncReader, NoiseAsyncWriter, PROTOCOL_VERSION,
    PairingUri, ServerHello, SigningKeypair, VerifyingPubkey, connect_ik_async, decode_line,
    redeem_payload,
};
use tokio::{
    io::{ReadHalf, WriteHalf},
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
    pub(crate) receiver: NoiseAsyncReader<ReadHalf<TcpStream>>,
    pub(crate) writer: NoiseAsyncWriter<WriteHalf<TcpStream>>,
    pub(crate) handshake_hash: [u8; 32],
    pub(crate) host_id: HostId,
    pub(crate) scope: Option<DeviceScope>,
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
        let session = connect_ik_async(&mut stream, device, &host_key).await?;
        let handshake_hash = session.handshake_hash();
        let (noise_reader, noise_writer) = session.split();
        let (read_half, write_half) = tokio::io::split(stream);
        let mut receiver = NoiseAsyncReader::new(read_half, noise_reader);
        let mut writer = NoiseAsyncWriter::new(write_half, noise_writer);
        let device_id = device.verifying_key().device_id();
        let payload = redeem_payload(&handshake_hash, &uri.ticket, &device_id, label);
        let signature = kg_domain::hex::encode(&device.sign(Domain::PairRedeem, &payload));
        writer
            .write_frame(&ClientFrame::PairRedeem {
                id: 1,
                ticket: uri.ticket.clone(),
                device_id: device_id.to_string(),
                label: label.to_owned(),
                signature,
            })
            .await?;
        let mut frames = FrameReader::new(MAX_FRAME_BYTES);
        let Some(line) = receiver.read_line(&mut frames).await? else {
            return Err(ClientError::Io(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "the host closed during pairing",
            )));
        };
        let reply = decode_line::<HostFrame>(&line)?;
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
        let session = connect_ik_async(&mut stream, &device, &config.host_key).await?;
        let handshake_hash = session.handshake_hash();
        let (noise_reader, noise_writer) = session.split();
        let (read_half, write_half) = tokio::io::split(stream);
        let mut receiver = NoiseAsyncReader::new(read_half, noise_reader);
        let mut writer = NoiseAsyncWriter::new(write_half, noise_writer);
        writer
            .write_frame(&ClientHello {
                protocol: PROTOCOL_VERSION,
                role: ClientRole::Ui,
                token: None,
                client: config.client_name.clone(),
                capabilities: Capabilities {
                    compact_grid: true,
                    workspace_deltas: true,
                },
            })
            .await?;
        let mut frames = FrameReader::new(MAX_FRAME_BYTES);
        let Some(line) = receiver.read_line(&mut frames).await? else {
            return Err(ClientError::Io(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "the host closed before hello",
            )));
        };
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
            writer,
            handshake_hash,
            host_id,
            scope: server.scope,
        })
    })
    .await
    .map_err(|_| ClientError::Timeout)?
}

pub(crate) async fn reader_task(
    mut receiver: NoiseAsyncReader<ReadHalf<TcpStream>>,
    events: mpsc::UnboundedSender<ConnEvent>,
) {
    let mut frames = FrameReader::new(MAX_FRAME_BYTES);
    loop {
        match receiver.read_line(&mut frames).await {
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
    mut writer: NoiseAsyncWriter<WriteHalf<TcpStream>>,
    mut frames: mpsc::Receiver<kg_protocol::ClientFrame>,
    events: mpsc::UnboundedSender<ConnEvent>,
) {
    while let Some(frame) = frames.recv().await {
        if let Err(error) = writer.write_frame(&frame).await {
            let _ = events.send(ConnEvent::Closed(ClientError::Io(error)));
            return;
        }
    }
}
