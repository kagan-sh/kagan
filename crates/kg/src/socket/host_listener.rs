use std::{
    io,
    net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    sync::{Arc, atomic::AtomicUsize},
    thread,
};

use kg_protocol::NoiseStream;

#[cfg(test)]
use std::path::PathBuf;

use super::{HANDSHAKE_TIMEOUT, Place, admit, v1};

const IK_FIRST_MESSAGES: [u16; 2] = [80, 96];
const XX_FIRST_MESSAGE: u16 = 32;

pub(crate) fn bind_loopback(port: u16) -> io::Result<TcpListener> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
    let local = listener.local_addr()?;
    if local.ip() != IpAddr::V4(Ipv4Addr::LOCALHOST) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "the host listener must bind 127.0.0.1",
        ));
    }
    Ok(listener)
}

#[cfg(test)]
pub(crate) fn serve_loopback(listener: TcpListener, host: Arc<dyn v1::Host>, data_dir: PathBuf) {
    match v1::HostAuth::load_or_create(data_dir) {
        Ok(auth) => serve_loopback_with_auth(listener, host, Arc::new(auth)),
        Err(error) => eprintln!("kg: host auth failed: {error}"),
    }
}

pub(crate) fn serve_loopback_with_auth(
    listener: TcpListener,
    host: Arc<dyn v1::Host>,
    auth: Arc<v1::HostAuth>,
) {
    let serving = Arc::new(AtomicUsize::new(0));
    if let Ok(addr) = listener.local_addr() {
        auth.set_endpoint(addr.to_string());
    }
    thread::spawn(move || {
        for stream in listener.incoming() {
            let host = Arc::clone(&host);
            match stream {
                Ok(stream) => {
                    if !admit(&serving) {
                        let _ = stream.shutdown(std::net::Shutdown::Both);
                        continue;
                    }
                    let serving = Arc::clone(&serving);
                    let auth = Arc::clone(&auth);
                    thread::spawn(move || {
                        let _place = Place(serving);
                        if let Err(error) = answer(stream, &host, &auth) {
                            eprintln!("kg: host connection failed: {error}");
                        }
                    });
                }
                Err(error) => eprintln!("kg: host accept failed: {error}"),
            }
        }
    });
}

fn answer(stream: TcpStream, host: &Arc<dyn v1::Host>, auth: &Arc<v1::HostAuth>) -> io::Result<()> {
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(HANDSHAKE_TIMEOUT))?;
    let control = stream.try_clone()?;
    let first = peek_length(&stream)?;
    let keypair = auth.identity().keypair();
    let (noise, ik) = if IK_FIRST_MESSAGES.contains(&first) {
        (NoiseStream::accept_ik(stream, keypair)?, true)
    } else if first == XX_FIRST_MESSAGE {
        (NoiseStream::accept_xx(stream, keypair)?, false)
    } else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "the peer did not start a noise handshake",
        ));
    };
    v1::accept(v1::Conn::noise(noise, control, ik), host, Some(auth))
}

fn peek_length(stream: &TcpStream) -> io::Result<u16> {
    let deadline = std::time::Instant::now() + HANDSHAKE_TIMEOUT;
    let mut prefix = [0_u8; 2];
    loop {
        let read = stream.peek(&mut prefix)?;
        if read == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "the peer closed before the noise handshake",
            ));
        }
        if read >= prefix.len() {
            return Ok(u16::from_be_bytes(prefix));
        }
        if std::time::Instant::now() >= deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "the noise handshake deadline expired",
            ));
        }
        thread::sleep(std::time::Duration::from_millis(1));
    }
}

pub(crate) fn start_with_auth(
    port: u16,
    host: Arc<dyn v1::Host>,
    auth: Arc<v1::HostAuth>,
) -> io::Result<SocketAddr> {
    let listener = bind_loopback(port)?;
    let addr = listener.local_addr()?;
    serve_loopback_with_auth(listener, host, auth);
    Ok(addr)
}
