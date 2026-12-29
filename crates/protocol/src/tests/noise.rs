use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Barrier, Condvar, Mutex, mpsc};
use std::thread;

use crate::{
    ClientFrame, CryptoError, NoiseHandshake, NoiseReader, NoiseSession, NoiseStream,
    SigningKeypair, VerifyingPubkey, decode_line,
};

struct Channel {
    buffer: VecDeque<u8>,
    closed: bool,
}

struct Duplex {
    incoming: Arc<(Mutex<Channel>, Condvar)>,
    outgoing: Arc<(Mutex<Channel>, Condvar)>,
    corrupt: Arc<AtomicBool>,
}

impl Duplex {
    fn pair() -> (Self, Self, Arc<AtomicBool>, Arc<AtomicBool>) {
        let first = Arc::new((
            Mutex::new(Channel {
                buffer: VecDeque::new(),
                closed: false,
            }),
            Condvar::new(),
        ));
        let second = Arc::new((
            Mutex::new(Channel {
                buffer: VecDeque::new(),
                closed: false,
            }),
            Condvar::new(),
        ));
        let corrupt_first = Arc::new(AtomicBool::new(false));
        let corrupt_second = Arc::new(AtomicBool::new(false));
        (
            Self {
                incoming: Arc::clone(&second),
                outgoing: Arc::clone(&first),
                corrupt: Arc::clone(&corrupt_first),
            },
            Self {
                incoming: first,
                outgoing: second,
                corrupt: Arc::clone(&corrupt_second),
            },
            corrupt_first,
            corrupt_second,
        )
    }
}

impl Read for Duplex {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let (lock, wake) = &*self.incoming;
        let mut channel = lock.lock().unwrap();
        loop {
            if !channel.buffer.is_empty() {
                let count = buf.len().min(channel.buffer.len());
                for slot in &mut buf[..count] {
                    *slot = channel.buffer.pop_front().unwrap();
                }
                return Ok(count);
            }
            if channel.closed {
                return Ok(0);
            }
            channel = wake.wait(channel).unwrap();
        }
    }
}

impl Write for Duplex {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let (lock, wake) = &*self.outgoing;
        let mut payload = buf.to_vec();
        if payload.len() > 2 && self.corrupt.swap(false, Ordering::SeqCst) {
            let last = payload.len() - 1;
            payload[last] ^= 0x01;
        }
        let mut channel = lock.lock().unwrap();
        channel.buffer.extend(payload);
        wake.notify_all();
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for Duplex {
    fn drop(&mut self) {
        let (lock, wake) = &*self.outgoing;
        let mut channel = lock.lock().unwrap();
        channel.closed = true;
        wake.notify_all();
    }
}

fn ik_pair(
    client_key: &SigningKeypair,
    server_key: &SigningKeypair,
) -> (NoiseStream<Duplex>, NoiseStream<Duplex>, Arc<AtomicBool>) {
    let (client, server, corrupt_client, _) = Duplex::pair();
    std::thread::scope(|scope| {
        let handle = scope.spawn(|| NoiseStream::accept_ik(server, server_key));
        let initiator =
            NoiseStream::connect_ik(client, client_key, &server_key.verifying_key()).unwrap();
        let responder = handle.join().unwrap().unwrap();
        (initiator, responder, corrupt_client)
    })
}

fn xx_pair(
    client_key: &SigningKeypair,
    server_key: &SigningKeypair,
) -> (NoiseStream<Duplex>, NoiseStream<Duplex>) {
    let (client, server, _, _) = Duplex::pair();
    std::thread::scope(|scope| {
        let handle = scope.spawn(|| NoiseStream::accept_xx(server, server_key));
        let initiator = NoiseStream::connect_xx(client, client_key).unwrap();
        let responder = handle.join().unwrap().unwrap();
        (initiator, responder)
    })
}

fn assert_static_exchange(
    client: &NoiseStream<Duplex>,
    server: &NoiseStream<Duplex>,
    client_key: &SigningKeypair,
    server_key: &SigningKeypair,
) {
    assert_eq!(client.handshake_hash(), server.handshake_hash());
    assert_eq!(
        client.remote_static(),
        Some(server_key.verifying_key().x25519_public_bytes().unwrap())
    );
    assert_eq!(
        server.remote_static(),
        Some(client_key.verifying_key().x25519_public_bytes().unwrap())
    );
}

fn write_handshake_frame(stream: &mut Duplex, handshake: &mut NoiseHandshake) -> io::Result<()> {
    let message = handshake.write_message()?;
    let len = u16::try_from(message.len()).map_err(|_| io::Error::other("too large"))?;
    stream.write_all(&len.to_be_bytes())?;
    stream.write_all(&message)?;
    stream.flush()
}

fn read_handshake_frame(stream: &mut Duplex, handshake: &mut NoiseHandshake) -> io::Result<()> {
    let mut prefix = [0u8; 2];
    stream.read_exact(&mut prefix)?;
    let mut message = vec![0u8; usize::from(u16::from_be_bytes(prefix))];
    stream.read_exact(&mut message)?;
    handshake.read_message(&message)
}

fn ik_sessions(
    client_key: &SigningKeypair,
    server_key: &SigningKeypair,
) -> (NoiseSession, NoiseSession) {
    let (client, server, _, _) = Duplex::pair();
    thread::scope(|scope| {
        let handle = scope.spawn(move || {
            let mut server = server;
            let mut handshake = NoiseHandshake::accept_ik(server_key).unwrap();
            read_handshake_frame(&mut server, &mut handshake).unwrap();
            write_handshake_frame(&mut server, &mut handshake).unwrap();
            handshake.into_session().unwrap()
        });
        let mut client = client;
        let mut handshake =
            NoiseHandshake::connect_ik(client_key, &server_key.verifying_key()).unwrap();
        write_handshake_frame(&mut client, &mut handshake).unwrap();
        read_handshake_frame(&mut client, &mut handshake).unwrap();
        let client_session = handshake.into_session().unwrap();
        (client_session, handle.join().unwrap())
    })
}

fn decode_wire(reader: &mut NoiseReader, mut wire: &[u8], max_bytes: usize) -> Vec<u8> {
    loop {
        assert!(wire.len() >= 2, "wire prefix");
        let len = usize::from(u16::from_be_bytes([wire[0], wire[1]]));
        assert!(wire.len() >= 2 + len, "wire frame");
        let frame = &wire[2..2 + len];
        if let Some(message) = reader.accept_frame(frame, max_bytes).unwrap() {
            return message;
        }
        wire = &wire[2 + len..];
    }
}

#[test]
fn split_halves_roundtrip_full_duplex_without_shared_lock() {
    let client_key = SigningKeypair::from_seed([40u8; 32]);
    let server_key = SigningKeypair::from_seed([41u8; 32]);
    let (client_session, server_session) = ik_sessions(&client_key, &server_key);
    assert_eq!(
        client_session.handshake_hash(),
        server_session.handshake_hash()
    );
    let (mut client_reader, mut client_writer) = client_session.split();
    let (mut server_reader, mut server_writer) = server_session.split();
    let (client_out, server_in) = mpsc::channel::<Vec<u8>>();
    let (server_out, client_in) = mpsc::channel::<Vec<u8>>();
    let start = Arc::new(Barrier::new(4));
    let writer_start = Arc::clone(&start);
    let client_writer = thread::spawn(move || {
        writer_start.wait();
        for seq in 0..200u32 {
            let payload = format!("client-{seq}");
            client_out
                .send(client_writer.encrypt_message(payload.as_bytes()).unwrap())
                .unwrap();
        }
    });
    let writer_start = Arc::clone(&start);
    let server_writer = thread::spawn(move || {
        writer_start.wait();
        for seq in 0..200u32 {
            let payload = format!("server-{seq}");
            server_out
                .send(server_writer.encrypt_message(payload.as_bytes()).unwrap())
                .unwrap();
        }
    });
    let reader_start = Arc::clone(&start);
    let server_reader = thread::spawn(move || {
        reader_start.wait();
        for seq in 0..200u32 {
            let wire = server_in.recv().unwrap();
            let message = decode_wire(&mut server_reader, &wire, 1024);
            assert_eq!(message, format!("client-{seq}").into_bytes());
        }
    });
    let reader_start = Arc::clone(&start);
    let client_reader = thread::spawn(move || {
        reader_start.wait();
        for seq in 0..200u32 {
            let wire = client_in.recv().unwrap();
            let message = decode_wire(&mut client_reader, &wire, 1024);
            assert_eq!(message, format!("server-{seq}").into_bytes());
        }
    });
    for handle in [client_writer, server_writer, server_reader, client_reader] {
        handle.join().expect("full-duplex thread joined");
    }
}

#[test]
fn split_halves_handle_large_and_empty_messages_concurrently() {
    let client_key = SigningKeypair::from_seed([42u8; 32]);
    let server_key = SigningKeypair::from_seed([43u8; 32]);
    let (client_session, server_session) = ik_sessions(&client_key, &server_key);
    let (mut client_reader, mut client_writer) = client_session.split();
    let (mut server_reader, mut server_writer) = server_session.split();
    let large: Vec<u8> = (0..140_000u32).map(|value| (value % 251) as u8).collect();
    let client_wire = client_writer.encrypt_message(&large).unwrap();
    let server_wire = server_writer.encrypt_message(b"").unwrap();
    assert_eq!(
        decode_wire(&mut server_reader, &client_wire, large.len()),
        large
    );
    assert_eq!(
        decode_wire(&mut client_reader, &server_wire, 16),
        Vec::<u8>::new()
    );
}

#[test]
fn noise_ik_roundtrips_with_converted_keys() {
    let client_key = SigningKeypair::from_seed([1u8; 32]);
    let server_key = SigningKeypair::from_seed([2u8; 32]);
    let (mut client, mut server, _) = ik_pair(&client_key, &server_key);
    assert_static_exchange(&client, &server, &client_key, &server_key);
    client.write_message(b"hello").unwrap();
    assert_eq!(server.read_message(1024).unwrap().unwrap(), b"hello");
    server.write_message(b"world").unwrap();
    assert_eq!(client.read_message(1024).unwrap().unwrap(), b"world");
    client.write_message(&[]).unwrap();
    assert_eq!(
        server.read_message(1024).unwrap().unwrap(),
        Vec::<u8>::new()
    );
}

#[test]
fn noise_ik_rejects_wrong_remote_key() {
    let client_key = SigningKeypair::from_seed([3u8; 32]);
    let server_key = SigningKeypair::from_seed([4u8; 32]);
    let wrong_key = SigningKeypair::from_seed([5u8; 32]).verifying_key();
    let (client, server, _, _) = Duplex::pair();
    let initiator = std::thread::scope(|scope| {
        let handle = scope.spawn(|| NoiseStream::accept_ik(server, &server_key));
        let initiator = NoiseStream::connect_ik(client, &client_key, &wrong_key);
        let _responder = handle.join().unwrap();
        initiator
    });
    assert!(
        initiator.is_err(),
        "the client accepted a responder that does not hold the pinned host key"
    );
}

#[test]
fn noise_ik_rejects_invalid_remote_key_upfront() {
    let client_key = SigningKeypair::from_seed([3u8; 32]);
    let (client, _, _, _) = Duplex::pair();
    let mut invalid_bytes = [0u8; 32];
    invalid_bytes[0] = 2;
    let invalid = VerifyingPubkey::from_bytes(invalid_bytes);
    assert_eq!(
        invalid.x25519_public_bytes(),
        Err(CryptoError::InvalidPublicKey)
    );
    let error = NoiseStream::connect_ik(client, &client_key, &invalid).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
}

#[test]
fn noise_rejects_empty_continuation_frame() {
    let client_key = SigningKeypair::from_seed([16u8; 32]);
    let server_key = SigningKeypair::from_seed([17u8; 32]);
    let (mut client, mut server, _) = ik_pair(&client_key, &server_key);
    client.write_empty_continuation().unwrap();
    let error = server.read_message(1024).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
}

#[test]
fn noise_xx_roundtrips_and_learns_static_keys() {
    let client_key = SigningKeypair::from_seed([6u8; 32]);
    let server_key = SigningKeypair::from_seed([7u8; 32]);
    let (mut client, mut server) = xx_pair(&client_key, &server_key);
    assert_static_exchange(&client, &server, &client_key, &server_key);
    client.write_message(b"xx-hello").unwrap();
    assert_eq!(server.read_message(1024).unwrap().unwrap(), b"xx-hello");
    server.write_message(b"xx-reply").unwrap();
    assert_eq!(client.read_message(1024).unwrap().unwrap(), b"xx-reply");
}

#[test]
fn noise_rejects_tampered_ciphertext() {
    let client_key = SigningKeypair::from_seed([8u8; 32]);
    let server_key = SigningKeypair::from_seed([9u8; 32]);
    let (mut client, mut server, corrupt_client) = ik_pair(&client_key, &server_key);
    corrupt_client.store(true, Ordering::SeqCst);
    client.write_message(b"secret").unwrap();
    let error = server.read_message(1024).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
}

#[test]
fn noise_chunks_large_messages_and_enforces_max_bytes() {
    let client_key = SigningKeypair::from_seed([10u8; 32]);
    let server_key = SigningKeypair::from_seed([11u8; 32]);
    let (mut client, mut server, _) = ik_pair(&client_key, &server_key);
    let payload: Vec<u8> = (0..70_000u32).map(|value| (value % 251) as u8).collect();
    client.write_message(&payload).unwrap();
    let received = server.read_message(payload.len()).unwrap().unwrap();
    assert_eq!(received, payload);
    client.write_message(b"after-chunks").unwrap();
    let error = server.read_message(4).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    let boundary = vec![1u8; 65_000];
    client.write_message(&boundary).unwrap();
    client.write_message(&boundary[..1]).unwrap();
    assert_eq!(server.read_message(65_000).unwrap().unwrap(), boundary);
    assert_eq!(server.read_message(10).unwrap().unwrap(), vec![1u8]);
}

#[test]
fn noise_frame_line_helpers_roundtrip_and_detect_eof() {
    let client_key = SigningKeypair::from_seed([14u8; 32]);
    let server_key = SigningKeypair::from_seed([15u8; 32]);
    let (mut client, mut server, _) = ik_pair(&client_key, &server_key);
    let frame = ClientFrame::Ping { seq: 42 };
    client.write_frame_line(&frame).unwrap();
    let line = server.read_frame_line().unwrap().unwrap();
    let decoded: ClientFrame = decode_line(&line).unwrap();
    assert_eq!(decoded, frame);
    drop(client);
    assert_eq!(server.read_frame_line().unwrap(), None);
}
