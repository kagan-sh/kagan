use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use crate::{ClientFrame, CryptoError, NoiseStream, SigningKeypair, VerifyingPubkey, decode_line};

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
    let result = std::thread::scope(|scope| {
        let handle = scope.spawn(|| NoiseStream::accept_ik(server, &server_key));
        let initiator = NoiseStream::connect_ik(client, &client_key, &wrong_key);
        let responder = handle.join().unwrap();
        (initiator.is_err(), responder.is_err())
    });
    assert!(result.0 || result.1);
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
fn noise_rejects_consecutive_rekeys() {
    let client_key = SigningKeypair::from_seed([18u8; 32]);
    let server_key = SigningKeypair::from_seed([19u8; 32]);
    let (mut client, mut server, _) = ik_pair(&client_key, &server_key);
    client.rekey().unwrap();
    client.rekey().unwrap();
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
fn noise_rekeys_in_both_directions() {
    let client_key = SigningKeypair::from_seed([12u8; 32]);
    let server_key = SigningKeypair::from_seed([13u8; 32]);
    let (mut client, mut server, _) = ik_pair(&client_key, &server_key);
    client.write_message(b"before").unwrap();
    assert_eq!(server.read_message(64).unwrap().unwrap(), b"before");
    client.rekey().unwrap();
    client.write_message(b"after-client-rekey").unwrap();
    assert_eq!(
        server.read_message(64).unwrap().unwrap(),
        b"after-client-rekey"
    );
    server.write_message(b"server-still").unwrap();
    assert_eq!(client.read_message(64).unwrap().unwrap(), b"server-still");
    server.rekey().unwrap();
    server.write_message(b"after-server-rekey").unwrap();
    assert_eq!(
        client.read_message(64).unwrap().unwrap(),
        b"after-server-rekey"
    );
    client.rekey().unwrap();
    client.write_message(b"second-rekey").unwrap();
    assert_eq!(server.read_message(64).unwrap().unwrap(), b"second-rekey");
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
