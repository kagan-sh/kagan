#![expect(
    clippy::unwrap_used,
    reason = "integration tests stop at the first broken step"
)]

use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use async_channel::{Sender, unbounded};
use kg::relay::{
    RelayAck, RelayBindProof, RelayChallenge, RelayConfig, RelayHello, RelayServer, bind_host_slot,
    connect_via_relay,
};
use kg_domain::hex;
use kg_protocol::{
    ClientFrame, Domain, HostFrame, HostId, NoiseStream, SigningKeypair, VerifyingPubkey,
    decode_line,
};
use serde::Serialize;
use serde::de::DeserializeOwned;

const SECRET: &str = "relay-zero-trust-secret-9f8e7d6c";
const PING_SEQ: u64 = 41;

struct RecordingStream {
    inner: TcpStream,
    bytes: Arc<Mutex<Vec<u8>>>,
}

impl Read for RecordingStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let read = self.inner.read(buf)?;
        if let Ok(mut bytes) = self.bytes.lock() {
            bytes.extend_from_slice(&buf[..read]);
        }
        Ok(read)
    }
}

impl Write for RecordingStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let written = self.inner.write(buf)?;
        if let Ok(mut bytes) = self.bytes.lock() {
            bytes.extend_from_slice(&buf[..written]);
        }
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

struct HostOutcome {
    hash: [u8; 32],
    frame: ClientFrame,
    secret: Vec<u8>,
    remote_static: Option<[u8; 32]>,
}

struct ClientOutcome {
    hash: [u8; 32],
    frame: HostFrame,
    remote_static: Option<[u8; 32]>,
}

struct TestServer {
    addr: SocketAddr,
    shutdown: Sender<()>,
    task: thread::JoinHandle<io::Result<()>>,
}

impl TestServer {
    fn start(config: RelayConfig) -> Self {
        let server = RelayServer::bind("127.0.0.1:0", config).unwrap();
        let addr = server.local_addr();
        let (shutdown, rx) = unbounded();
        let task = thread::spawn(move || {
            futures::executor::block_on(server.run(async move {
                let _ = rx.recv().await;
            }))
        });
        Self {
            addr,
            shutdown,
            task,
        }
    }

    fn stop(self) {
        let Self { shutdown, task, .. } = self;
        shutdown.try_send(()).unwrap();
        task.join().unwrap().unwrap();
    }
}

fn run_host(addr: SocketAddr, keypair: &SigningKeypair) -> HostOutcome {
    let stream = TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    stream
        .set_write_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let stream = bind_host_slot(stream, keypair).unwrap();
    let mut noise = NoiseStream::accept_ik(stream, keypair).unwrap();
    let hash = noise.handshake_hash();
    let remote_static = noise.remote_static();
    let line = noise.read_frame_line().unwrap().unwrap();
    let frame = decode_line(&line).unwrap();
    noise
        .write_frame_line(&HostFrame::Pong { seq: PING_SEQ })
        .unwrap();
    let secret = noise.read_message(1024).unwrap().unwrap();
    HostOutcome {
        hash,
        frame,
        secret,
        remote_static,
    }
}

fn connect_client(
    addr: SocketAddr,
    host_id: &HostId,
    recorded: &Arc<Mutex<Vec<u8>>>,
) -> RecordingStream {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok(stream) = TcpStream::connect(addr) {
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            stream
                .set_write_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let recording = RecordingStream {
                inner: stream,
                bytes: Arc::clone(recorded),
            };
            if let Ok(stream) = connect_via_relay(recording, host_id) {
                return stream;
            }
        }
        assert!(
            Instant::now() < deadline,
            "relay did not accept the client in time"
        );
        thread::sleep(Duration::from_millis(10));
    }
}

fn run_client(
    addr: SocketAddr,
    host_id: HostId,
    host_key: VerifyingPubkey,
    keypair: &SigningKeypair,
    recorded: &Arc<Mutex<Vec<u8>>>,
) -> ClientOutcome {
    let stream = connect_client(addr, &host_id, recorded);
    let mut noise = NoiseStream::connect_ik(stream, keypair, &host_key).unwrap();
    let hash = noise.handshake_hash();
    let remote_static = noise.remote_static();
    noise
        .write_frame_line(&ClientFrame::Ping { seq: PING_SEQ })
        .unwrap();
    let line = noise.read_frame_line().unwrap().unwrap();
    let frame = decode_line(&line).unwrap();
    noise.write_message(SECRET.as_bytes()).unwrap();
    ClientOutcome {
        hash,
        frame,
        remote_static,
    }
}

fn write_relay_line(writer: &mut impl Write, value: &impl Serialize) -> io::Result<()> {
    kg_protocol::write_frame_line(writer, value)
}

fn read_relay_line(reader: &mut impl Read) -> io::Result<String> {
    let mut line = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        if reader.read(&mut byte)? == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "relay closed the connection",
            ));
        }
        if byte[0] == b'\n' {
            break;
        }
        line.push(byte[0]);
    }
    String::from_utf8(line).map_err(io::Error::other)
}

fn read_relay_json<T: DeserializeOwned>(reader: &mut impl Read) -> io::Result<T> {
    let line = read_relay_line(reader)?;
    serde_json::from_str(&line).map_err(io::Error::other)
}

fn send_host_hello(stream: &mut TcpStream, host_id: HostId) -> RelayChallenge {
    write_relay_line(stream, &RelayHello::HostBind { host_id }).unwrap();
    read_relay_json(stream).unwrap()
}

fn send_bind_proof(stream: &mut TcpStream, keypair: &SigningKeypair, challenge: &RelayChallenge) {
    let nonce = hex::decode(&challenge.nonce).unwrap();
    let signature = hex::encode(&keypair.sign(Domain::RelayBind, &nonce));
    write_relay_line(stream, &RelayBindProof { signature }).unwrap();
}

fn raw_host_bind(addr: SocketAddr, keypair: &SigningKeypair) -> TcpStream {
    let host_id = keypair.verifying_key().host_id();
    let mut stream = TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let challenge = send_host_hello(&mut stream, host_id);
    send_bind_proof(&mut stream, keypair, &challenge);
    let ack: RelayAck = read_relay_json(&mut stream).unwrap();
    assert_eq!(ack, RelayAck::Bound);
    thread::sleep(Duration::from_millis(20));
    stream
}

fn assert_connection_closed(stream: &mut TcpStream) {
    let mut byte = [0u8; 1];
    match stream.read(&mut byte) {
        Ok(0) => {}
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::ConnectionReset
                    | io::ErrorKind::BrokenPipe
                    | io::ErrorKind::UnexpectedEof
                    | io::ErrorKind::ConnectionAborted
            ) => {}
        other => panic!("relay did not close the connection: {other:?}"),
    }
}

#[test]
fn noise_ik_runs_end_to_end_over_relay() {
    let server = TestServer::start(RelayConfig::default());
    let host_key = SigningKeypair::generate();
    let host_id = host_key.verifying_key().host_id();
    let host_pub = host_key.verifying_key();
    let client_key = SigningKeypair::generate();
    let client_pub = client_key.verifying_key();
    let addr = server.addr;
    let host = thread::spawn(move || run_host(addr, &host_key));
    let recorded = Arc::new(Mutex::new(Vec::new()));
    let client_recorded = Arc::clone(&recorded);
    let client =
        thread::spawn(move || run_client(addr, host_id, host_pub, &client_key, &client_recorded));
    let host = host.join().unwrap();
    let client = client.join().unwrap();
    assert_eq!(host.hash, client.hash);
    assert_eq!(host.frame, ClientFrame::Ping { seq: PING_SEQ });
    assert_eq!(client.frame, HostFrame::Pong { seq: PING_SEQ });
    assert_eq!(host.secret, SECRET.as_bytes());
    assert_eq!(
        host.remote_static,
        Some(client_pub.x25519_public_bytes().unwrap())
    );
    assert_eq!(
        client.remote_static,
        Some(host_pub.x25519_public_bytes().unwrap())
    );
    {
        let recorded = recorded.lock().unwrap();
        assert!(!recorded.is_empty());
        assert!(String::from_utf8_lossy(&recorded).contains("client_connect"));
        assert!(
            !recorded
                .windows(SECRET.len())
                .any(|window| window == SECRET.as_bytes())
        );
    }
    server.stop();
}

#[test]
fn relay_rejects_spoofed_host_id() {
    let server = TestServer::start(RelayConfig::default());
    let host_a = SigningKeypair::generate();
    let host_b = SigningKeypair::generate();
    let host_a_id = host_a.verifying_key().host_id();
    let mut stream = TcpStream::connect(server.addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let challenge = send_host_hello(&mut stream, host_a_id);
    send_bind_proof(&mut stream, &host_b, &challenge);
    assert_connection_closed(&mut stream);
    let client = TcpStream::connect(server.addr).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    assert!(connect_via_relay(client, &host_a_id).is_err());
    server.stop();
}

#[test]
fn relay_rejects_unknown_host_id() {
    let server = TestServer::start(RelayConfig::default());
    let host_id = SigningKeypair::generate().verifying_key().host_id();
    let stream = TcpStream::connect(server.addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    assert!(connect_via_relay(stream, &host_id).is_err());
    server.stop();
}

#[test]
fn relay_rejects_oversized_greeting() {
    let server = TestServer::start(RelayConfig::default());
    let mut stream = TcpStream::connect(server.addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let mut payload = vec![b'a'; kg_protocol::MAX_PREAUTH_FRAME_BYTES + 1];
    payload.push(b'\n');
    let _ = stream.write_all(&payload);
    let _ = stream.flush();
    assert_connection_closed(&mut stream);
    server.stop();
}

#[test]
fn relay_times_out_stalled_handshake_and_stops_cleanly() {
    let config = RelayConfig {
        handshake_timeout: Duration::from_millis(150),
        idle_timeout: Duration::from_secs(1),
        ..RelayConfig::default()
    };
    let server = TestServer::start(config);
    let mut stream = TcpStream::connect(server.addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    stream.write_all(b"{\"type\":\"host_bind\"").unwrap();
    stream.flush().unwrap();
    assert_connection_closed(&mut stream);
    server.stop();
}

#[test]
fn relay_enforces_slot_and_splice_limits() {
    let config = RelayConfig {
        max_slots: 1,
        max_active_splices: 0,
        ..RelayConfig::default()
    };
    let server = TestServer::start(config);
    let host = SigningKeypair::generate();
    let host_id = host.verifying_key().host_id();
    let _first = raw_host_bind(server.addr, &host);
    let other = SigningKeypair::generate();
    let other_id = other.verifying_key().host_id();
    let mut second = TcpStream::connect(server.addr).unwrap();
    second
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    write_relay_line(&mut second, &RelayHello::HostBind { host_id: other_id }).unwrap();
    assert_connection_closed(&mut second);
    let client = TcpStream::connect(server.addr).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    assert!(connect_via_relay(client, &host_id).is_err());
    server.stop();
}

#[test]
fn relay_closes_idle_splice() {
    let config = RelayConfig {
        handshake_timeout: Duration::from_secs(1),
        idle_timeout: Duration::from_millis(150),
        ..RelayConfig::default()
    };
    let server = TestServer::start(config);
    let host = SigningKeypair::generate();
    let host_id = host.verifying_key().host_id();
    let _host_stream = raw_host_bind(server.addr, &host);
    let client = TcpStream::connect(server.addr).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let mut client = connect_via_relay(client, &host_id).unwrap();
    let started = Instant::now();
    assert_connection_closed(&mut client);
    assert!(started.elapsed() < Duration::from_secs(1));
    server.stop();
}
