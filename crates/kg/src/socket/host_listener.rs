use std::{
    fmt, io,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener},
    str::FromStr,
    sync::{Arc, atomic::AtomicUsize},
};

use kg_protocol::{NoiseHandshake, SigningKeypair};

#[cfg(test)]
use std::path::PathBuf;

use super::{
    HANDSHAKE_TIMEOUT, Place, admit, spawn_task,
    v1::{self, Exposure},
};

const IK_FIRST_MESSAGES: [u16; 2] = [80, 96];
const XX_FIRST_MESSAGE: u16 = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Listen {
    Port(u16),
    Addr(SocketAddr),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Advertise(String);

impl Advertise {
    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Advertise {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for Advertise {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        if text.is_empty()
            || text.len() > 255
            || text.chars().any(|ch| ch.is_control() || ch.is_whitespace())
        {
            return Err("--advertise needs <host>:<port>".into());
        }
        let (host, port, bracketed) = if let Some(rest) = text.strip_prefix('[') {
            let (host, port) = rest
                .split_once("]:")
                .ok_or_else(|| "--advertise needs a bracketed IPv6 address and port".to_owned())?;
            (host, port, true)
        } else {
            let (host, port) = text
                .rsplit_once(':')
                .ok_or_else(|| "--advertise needs <host>:<port>".to_owned())?;
            if host.contains(':') {
                return Err("--advertise needs brackets around an IPv6 address".into());
            }
            (host, port, false)
        };
        let port: u16 = port
            .parse()
            .map_err(|_| "--advertise port must be from 1 to 65535".to_owned())?;
        if host.is_empty() || port == 0 {
            return Err("--advertise needs a reachable <host>:<port>".into());
        }
        let reachable = if bracketed {
            host.parse::<Ipv6Addr>()
                .is_ok_and(|ip| !ip.is_unspecified())
        } else if let Ok(ip) = host.parse::<IpAddr>() {
            !ip.is_unspecified()
        } else {
            valid_hostname(host)
        };
        if !reachable {
            return Err("--advertise needs a reachable <host>:<port>".into());
        }
        Ok(Self(text.to_owned()))
    }
}

fn valid_hostname(host: &str) -> bool {
    host.len() <= 253
        && host.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || ch == '-')
        })
}

impl Listen {
    pub(crate) fn socket_addr(&self) -> SocketAddr {
        match self {
            Self::Port(port) => SocketAddr::from((Ipv4Addr::LOCALHOST, *port)),
            Self::Addr(addr) => *addr,
        }
    }
}

impl fmt::Display for Listen {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Port(port) => port.fmt(f),
            Self::Addr(addr) => addr.fmt(f),
        }
    }
}

impl FromStr for Listen {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        if let Ok(port) = text.parse::<u16>() {
            return Ok(Self::Port(port));
        }
        text.parse::<SocketAddr>()
            .map(Self::Addr)
            .map_err(|error| format!("--listen needs <port> or <ip>:<port>: {error}"))
    }
}

#[cfg(test)]
pub(crate) fn bind_loopback(port: u16) -> io::Result<TcpListener> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
    let local = listener.local_addr()?;
    if local.ip() != std::net::IpAddr::V4(Ipv4Addr::LOCALHOST) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "the host listener must bind 127.0.0.1",
        ));
    }
    Ok(listener)
}

fn bind(listen: &Listen) -> io::Result<TcpListener> {
    TcpListener::bind(listen.socket_addr())
}

#[cfg(test)]
pub(crate) fn serve_loopback(listener: TcpListener, host: Arc<dyn v1::Host>, data_dir: PathBuf) {
    match v1::HostAuth::load_or_create(data_dir) {
        Ok(auth) => serve_loopback_with_auth(listener, host, Arc::new(auth)),
        Err(error) => eprintln!("kg: host auth failed: {error}"),
    }
}

#[cfg(test)]
pub(crate) fn serve_loopback_with_auth(
    listener: TcpListener,
    host: Arc<dyn v1::Host>,
    auth: Arc<v1::HostAuth>,
) {
    serve_with_auth(listener, host, auth);
}

#[cfg(test)]
pub(crate) fn serve_loopback_with_auth_timeout(
    listener: TcpListener,
    host: Arc<dyn v1::Host>,
    auth: Arc<v1::HostAuth>,
    timeout: std::time::Duration,
) {
    serve_with_auth_timeout(listener, host, auth, timeout);
}

pub(crate) fn serve_with_auth(
    listener: TcpListener,
    host: Arc<dyn v1::Host>,
    auth: Arc<v1::HostAuth>,
) {
    serve_with_timeout(listener, host, auth, HANDSHAKE_TIMEOUT, None);
}

#[cfg(test)]
pub(crate) fn serve_with_auth_timeout(
    listener: TcpListener,
    host: Arc<dyn v1::Host>,
    auth: Arc<v1::HostAuth>,
    timeout: std::time::Duration,
) {
    serve_with_timeout(listener, host, auth, timeout, None);
}

fn serve_with_timeout(
    listener: TcpListener,
    host: Arc<dyn v1::Host>,
    auth: Arc<v1::HostAuth>,
    handshake_timeout: std::time::Duration,
    advertise: Option<String>,
) {
    let serving = Arc::new(AtomicUsize::new(0));
    let exposure = match listener.local_addr() {
        Ok(addr) => {
            let endpoint = advertise.unwrap_or_else(|| {
                if addr.ip().is_unspecified() {
                    format!("127.0.0.1:{}", addr.port())
                } else {
                    addr.to_string()
                }
            });
            auth.set_endpoint(endpoint);
            if addr.ip().is_loopback() {
                Exposure::Loopback
            } else {
                Exposure::Remote
            }
        }
        Err(_) => Exposure::Remote,
    };
    spawn_task(async move {
        if let Err(error) = listener.set_nonblocking(true) {
            eprintln!("kg: host listener failed: {error}");
            return;
        }
        let listener = match tokio::net::TcpListener::from_std(listener) {
            Ok(listener) => listener,
            Err(error) => {
                eprintln!("kg: host listener failed: {error}");
                return;
            }
        };
        loop {
            let stream = match listener.accept().await {
                Ok((stream, _)) => stream,
                Err(error) => {
                    eprintln!("kg: host accept failed: {error}");
                    continue;
                }
            };
            if !admit(&serving) {
                drop(stream);
                continue;
            }
            let serving = Arc::clone(&serving);
            let host = Arc::clone(&host);
            let auth = Arc::clone(&auth);
            spawn_task(async move {
                let _place = Place(serving);
                if let Err(error) = answer(stream, &host, &auth, exposure, handshake_timeout).await
                {
                    eprintln!("kg: host connection failed: {error}");
                }
            });
        }
    });
}

async fn answer(
    stream: tokio::net::TcpStream,
    host: &Arc<dyn v1::Host>,
    auth: &Arc<v1::HostAuth>,
    exposure: Exposure,
    handshake_timeout: std::time::Duration,
) -> io::Result<()> {
    let keypair = auth.identity().keypair();
    let transport =
        tokio::time::timeout(handshake_timeout, accept_noise(stream, keypair, exposure))
            .await
            .map_err(|_| {
                io::Error::new(
                    io::ErrorKind::TimedOut,
                    "the noise handshake deadline expired",
                )
            })??;
    v1::accept(transport, host, Some(auth), exposure, handshake_timeout).await
}

async fn accept_noise(
    mut stream: tokio::net::TcpStream,
    keypair: &SigningKeypair,
    exposure: Exposure,
) -> io::Result<v1::Transport> {
    stream.set_nodelay(true)?;
    let first = super::v1::transport::read_frame_async(&mut stream)
        .await?
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "the peer closed before the noise handshake",
            )
        })?;
    let len = u16::try_from(first.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "noise frame is too large"))?;
    let ik = if IK_FIRST_MESSAGES.contains(&len) {
        true
    } else if len == XX_FIRST_MESSAGE {
        if exposure == Exposure::Remote {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "non-loopback listeners require a noise ik handshake",
            ));
        }
        false
    } else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "the peer did not start a noise handshake",
        ));
    };
    let mut handshake = if ik {
        NoiseHandshake::accept_ik(keypair)?
    } else {
        NoiseHandshake::accept_xx(keypair)?
    };
    handshake.read_message(&first)?;
    let second = handshake.write_message()?;
    super::v1::transport::write_frame_async(&mut stream, &second).await?;
    if !ik {
        let third = super::v1::transport::read_frame_async(&mut stream)
            .await?
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "the peer closed during the noise handshake",
                )
            })?;
        handshake.read_message(&third)?;
    }
    let session = handshake.into_session()?;
    Ok(v1::Transport::noise(stream, session, ik))
}

pub(crate) fn start_with_auth(
    listen: Listen,
    host: Arc<dyn v1::Host>,
    auth: Arc<v1::HostAuth>,
) -> io::Result<SocketAddr> {
    let listener = bind(&listen)?;
    let addr = listener.local_addr()?;
    serve_with_auth(listener, host, auth);
    Ok(addr)
}

pub(crate) fn start_with_auth_advertise(
    listen: Listen,
    host: Arc<dyn v1::Host>,
    auth: Arc<v1::HostAuth>,
    advertise: Option<Advertise>,
) -> io::Result<SocketAddr> {
    let Some(advertise) = advertise else {
        return start_with_auth(listen, host, auth);
    };
    let listener = bind(&listen)?;
    let addr = listener.local_addr()?;
    serve_with_timeout(listener, host, auth, HANDSHAKE_TIMEOUT, Some(advertise.0));
    Ok(addr)
}
