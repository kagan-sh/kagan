use std::{
    ffi::OsStr,
    io::{self, BufReader, Read, Write},
    net::{IpAddr, SocketAddr, TcpStream},
    time::Duration,
};

use kg_domain::{Op, OpError, OpResult};
use kg_protocol::{
    Capabilities, ClientFrame, ClientHello, ClientRole, DeviceScope, Domain, HostFrame,
    NoiseStream, PROTOCOL_VERSION, PairingUri, ServerHello, SigningKeypair, VerifyingPubkey,
    decode_line, read_frame_line, write_frame_line,
};
use serde::Serialize;

#[cfg(unix)]
use super::before_connect;
use super::host_token::HostToken;
use super::hosts::{self, HostAlias};
use super::identity::DeviceIdentity;
use super::name;
use super::pairing::redeem_payload;
use crate::data_folder::{data_dir_from_env, non_empty};
use crate::local_socket::Stream;

mod noise;

use noise::NoiseConn;

#[derive(Debug)]
pub(crate) struct PairOutcome {
    pub(crate) host_id: String,
    pub(crate) device_id: String,
    pub(crate) scope: DeviceScope,
}

#[derive(Serialize)]
#[serde(tag = "type", content = "payload", rename_all = "snake_case")]
enum BorrowedClientFrame<'a> {
    Dispatch { id: u64, op: &'a Op },
}

pub(crate) struct Client(Inner);

enum Inner {
    Local {
        session: Session<Stream>,
        connected: bool,
    },
    Loopback(Box<Session<NoiseConn>>),
}

impl Client {
    pub(crate) fn connect(name: &OsStr) -> io::Result<Self> {
        let stream = Stream::connect(name)?;
        Ok(Self(Inner::Local {
            session: Session::new(BufReader::new(stream)),
            connected: false,
        }))
    }

    pub(crate) fn open(location: &OsStr) -> io::Result<Self> {
        #[cfg(unix)]
        before_connect(location)?;
        Self::connect(name(location)?)
    }

    pub(crate) fn probe(location: &OsStr) -> bool {
        Self::probe_with_timeout(location, Duration::from_secs(2))
    }

    pub(crate) fn probe_with_timeout(location: &OsStr, timeout: Duration) -> bool {
        let (send, receive) = std::sync::mpsc::sync_channel(1);
        let location = location.to_os_string();
        std::thread::spawn(move || {
            let ok = match Self::open(&location) {
                Ok(mut client) => client.greet().is_ok(),
                Err(_) => false,
            };
            let _ = send.try_send(ok);
        });
        receive.recv_timeout(timeout).is_ok_and(|ok| ok)
    }

    pub(crate) fn host_id(&mut self) -> Result<String, OpError> {
        self.ready()?;
        match &self.0 {
            Inner::Local { session, .. } => Ok(session.host_id()),
            Inner::Loopback(session) => Ok(session.host_id()),
        }
    }

    fn ready(&mut self) -> Result<(), OpError> {
        if let Inner::Local { session, connected } = &mut self.0
            && !*connected
        {
            session.handshake(host_token().ok())?;
            *connected = true;
        }
        Ok(())
    }

    fn greet(&mut self) -> Result<(), OpError> {
        self.ready()
    }

    pub(crate) fn pair_start(&mut self, label: &str) -> Result<serde_json::Value, OpError> {
        let label = label.to_owned();
        self.pair_request(move |id| ClientFrame::PairStart { id, label })
    }

    pub(crate) fn pair_list(&mut self) -> Result<serde_json::Value, OpError> {
        self.pair_request(|id| ClientFrame::PairList { id })
    }

    pub(crate) fn pair_revoke(&mut self, device_id: &str) -> Result<serde_json::Value, OpError> {
        let device_id = device_id.to_owned();
        self.pair_request(move |id| ClientFrame::PairRevoke { id, device_id })
    }

    fn pair_request(
        &mut self,
        build: impl FnOnce(u64) -> ClientFrame,
    ) -> Result<serde_json::Value, OpError> {
        self.ready()?;
        let reply = match &mut self.0 {
            Inner::Local { session, .. } => session.pair_request(build)?,
            Inner::Loopback(session) => session.pair_request(build)?,
        };
        let HostFrame::Reply { result, .. } = reply else {
            return Err(OpError::Failed("unexpected host reply".into()));
        };
        let result: Result<Box<OpResult>, OpError> = result.into();
        let OpResult::Text(text) = *result? else {
            return Err(OpError::Failed("unexpected host reply".into()));
        };
        serde_json::from_str(&text).map_err(|error| OpError::Failed(error.to_string()))
    }

    pub(crate) fn connect_target(target: &OsStr) -> Result<Self, OpError> {
        if let Some(addr) = tcp_target(target)? {
            return Self::connect_loopback(addr);
        }
        Self::open(target).map_err(OpError::from)
    }

    fn connect_loopback(addr: SocketAddr) -> Result<Self, OpError> {
        let stream = TcpStream::connect(addr)
            .map_err(|error| OpError::Failed(format!("cannot connect to {addr}: {error}")))?;
        stream.set_nodelay(true)?;
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        let control = stream.try_clone()?;
        let device = SigningKeypair::generate();
        let noise = NoiseStream::connect_xx(stream, &device)?;
        let conn = NoiseConn::new(noise, control);
        let mut session = Session::new(BufReader::new(conn));
        session.handshake(Some(host_token()?))?;
        session.reader.get_ref().set_read_timeout(None);
        Ok(Self(Inner::Loopback(Box::new(session))))
    }

    pub(crate) fn connect_host(alias: &str) -> Result<Self, OpError> {
        let data_dir =
            data_dir_from_env().map_err(|error| OpError::Failed(format!("{error:#}")))?;
        let record = hosts::load_alias(&data_dir, alias)
            .map_err(|error| OpError::Failed(error.to_string()))?;
        let endpoint: SocketAddr = record
            .endpoint
            .parse()
            .map_err(|_| OpError::Failed(format!("invalid host endpoint {}", record.endpoint)))?;
        let host_id = record
            .host_id
            .parse::<kg_protocol::HostId>()
            .map_err(|error| OpError::Invalid(format!("invalid host id: {error}")))?;
        let host_key = VerifyingPubkey::from_bytes(*host_id.as_pubkey_bytes());
        let device = DeviceIdentity::load_or_create(&data_dir)
            .map_err(|error| OpError::Failed(format!("cannot load device identity: {error}")))?;
        let stream = TcpStream::connect(endpoint)
            .map_err(|error| OpError::Failed(format!("cannot connect to {endpoint}: {error}")))?;
        stream.set_nodelay(true)?;
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        let control = stream.try_clone()?;
        let noise = NoiseStream::connect_ik(stream, device.keypair(), &host_key)?;
        let conn = NoiseConn::new(noise, control);
        let mut session = Session::new(BufReader::new(conn));
        session.handshake(record.token)?;
        session.reader.get_ref().set_read_timeout(None);
        Ok(Self(Inner::Loopback(Box::new(session))))
    }

    pub(crate) fn pair_with_uri(
        uri: &PairingUri,
        alias: Option<&str>,
        label: &str,
    ) -> Result<PairOutcome, OpError> {
        let endpoint_text = uri
            .endpoints
            .first()
            .ok_or_else(|| OpError::Invalid("the pairing uri has no network endpoint".into()))?;
        let endpoint: SocketAddr = endpoint_text
            .parse()
            .map_err(|_| OpError::Invalid(format!("invalid pairing endpoint {endpoint_text}")))?;
        let data_dir =
            data_dir_from_env().map_err(|error| OpError::Failed(format!("{error:#}")))?;
        let device = DeviceIdentity::load_or_create(&data_dir)
            .map_err(|error| OpError::Failed(format!("cannot load device identity: {error}")))?;
        let host_key = VerifyingPubkey::from_bytes(*uri.host_id.as_pubkey_bytes());
        let stream = TcpStream::connect(endpoint)
            .map_err(|error| OpError::Failed(format!("cannot connect to {endpoint}: {error}")))?;
        stream.set_nodelay(true)?;
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        let mut noise = NoiseStream::connect_ik(stream, device.keypair(), &host_key)?;
        let handshake_hash = noise.handshake_hash();
        let device_id = device.device_id();
        let payload = redeem_payload(&handshake_hash, &uri.ticket, &device_id, label);
        let signature =
            kg_domain::hex::encode(&device.keypair().sign(Domain::PairRedeem, &payload));
        let frame = ClientFrame::PairRedeem {
            id: 1,
            ticket: uri.ticket.clone(),
            device_id: device_id.to_string(),
            label: label.to_owned(),
            signature,
        };
        noise.write_frame_line(&frame)?;
        let line = noise
            .read_frame_line()?
            .ok_or_else(|| OpError::Failed("the host closed during pairing".into()))?;
        let reply: HostFrame =
            decode_line(&line).map_err(|error| OpError::Failed(error.to_string()))?;
        match reply {
            HostFrame::PairRedeemed {
                id: 1,
                host_id,
                device_id: returned,
                scope,
            } => {
                if host_id != uri.host_id.to_string() {
                    return Err(OpError::Invalid(
                        "the host answered with another host id".into(),
                    ));
                }
                if returned != device_id.to_string() {
                    return Err(OpError::Invalid(
                        "the host answered with another device id".into(),
                    ));
                }
                if let Some(alias) = alias {
                    hosts::save_alias(
                        &data_dir,
                        alias,
                        HostAlias {
                            host_id: host_id.clone(),
                            endpoint: endpoint.to_string(),
                            token: None,
                        },
                    )
                    .map_err(|error| OpError::Failed(format!("cannot save host alias: {error}")))?;
                }
                Ok(PairOutcome {
                    host_id,
                    device_id: returned,
                    scope,
                })
            }
            HostFrame::Reply { result, .. } => {
                let result: Result<Box<OpResult>, OpError> = result.into();
                Err(result
                    .err()
                    .unwrap_or_else(|| OpError::Failed("pairing was refused".into())))
            }
            _ => Err(OpError::Failed("unexpected pairing reply".into())),
        }
    }

    pub(crate) fn call(&mut self, op: &Op) -> Result<OpResult, OpError> {
        self.call_to(op, &mut io::stderr())
    }

    pub(crate) fn call_to(
        &mut self,
        op: &Op,
        notices: &mut impl Write,
    ) -> Result<OpResult, OpError> {
        match &mut self.0 {
            Inner::Local { session, connected } => {
                if !*connected {
                    session.handshake(None)?;
                    *connected = true;
                }
                session.call(op, notices)
            }
            Inner::Loopback(session) => session.call(op, notices),
        }
    }
}

fn tcp_target(target: &OsStr) -> Result<Option<SocketAddr>, OpError> {
    let Some(text) = target.to_str() else {
        return Ok(None);
    };
    if let Ok(addr) = text.parse::<SocketAddr>() {
        return loopback(addr, text).map(Some);
    }
    let Some((host, _port)) = text.rsplit_once(':') else {
        return Ok(None);
    };
    let host = host
        .strip_prefix('[')
        .and_then(|host| host.strip_suffix(']'))
        .unwrap_or(host);
    if host.eq_ignore_ascii_case("localhost") || host.parse::<IpAddr>().is_ok() {
        return Err(OpError::Invalid(format!(
            "--connect needs a loopback TCP address like 127.0.0.1:<port>, got {text}"
        )));
    }
    Ok(None)
}

fn loopback(addr: SocketAddr, text: &str) -> Result<SocketAddr, OpError> {
    if addr.ip().is_loopback() {
        Ok(addr)
    } else {
        Err(OpError::Invalid(format!(
            "--connect only dials loopback TCP addresses; refusing {text}"
        )))
    }
}

fn host_token() -> Result<String, OpError> {
    if let Some(value) = non_empty(std::env::var_os("KG_HOST_TOKEN")) {
        let text = value
            .to_str()
            .ok_or_else(|| OpError::Invalid("KG_HOST_TOKEN must be UTF-8".into()))?;
        let token = text.trim();
        if !token.is_empty() {
            return Ok(token.to_owned());
        }
    }
    let data_dir = data_dir_from_env().map_err(|error| OpError::Failed(format!("{error:#}")))?;
    HostToken::load(&data_dir)
        .map(|token| token.as_str().to_owned())
        .map_err(|error| {
            OpError::Failed(format!(
                "cannot read {}: {error}",
                data_dir.join("host.token").display()
            ))
        })
}

struct Session<R> {
    reader: BufReader<R>,
    next_id: u64,
    host_id: String,
}

impl<R: Read + Write> Session<R> {
    fn new(reader: BufReader<R>) -> Self {
        Self {
            reader,
            next_id: 1,
            host_id: String::new(),
        }
    }

    fn host_id(&self) -> String {
        self.host_id.clone()
    }

    fn handshake(&mut self, token: Option<String>) -> Result<(), OpError> {
        let hello = ClientHello {
            protocol: PROTOCOL_VERSION,
            role: ClientRole::Cli,
            token,
            client: format!("kg/{}", env!("CARGO_PKG_VERSION")),
            capabilities: Capabilities::default(),
        };
        write_frame_line(self.reader.get_mut(), &hello)?;
        let line = read_line(&mut self.reader)?;
        let server: ServerHello = match decode_line(&line) {
            Ok(server) => server,
            Err(_) => {
                return match decode_line::<OpError>(&line) {
                    Ok(error) => Err(error),
                    Err(_) => Err(OpError::Failed(format!(
                        "host refused the session: {}",
                        line.trim_end()
                    ))),
                };
            }
        };
        if server.protocol != PROTOCOL_VERSION {
            return Err(OpError::Failed(format!(
                "unsupported protocol {}; this client speaks {PROTOCOL_VERSION}",
                server.protocol
            )));
        }
        self.host_id = server.host_id;
        Ok(())
    }

    fn pair_request(
        &mut self,
        build: impl FnOnce(u64) -> ClientFrame,
    ) -> Result<HostFrame, OpError> {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        write_frame_line(self.reader.get_mut(), &build(id))?;
        loop {
            let line = read_line(&mut self.reader)?;
            let reply: HostFrame =
                decode_line(&line).map_err(|error| OpError::Failed(error.to_string()))?;
            if matches!(&reply, HostFrame::Reply { id: seen, .. } if *seen == id) {
                return Ok(reply);
            }
        }
    }

    fn call(&mut self, op: &Op, notices: &mut impl Write) -> Result<OpResult, OpError> {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        write_frame_line(
            self.reader.get_mut(),
            &BorrowedClientFrame::Dispatch { id, op },
        )?;
        let mut asked = false;
        let result = loop {
            let line = read_line(&mut self.reader)?;
            let frame: HostFrame =
                decode_line(&line).map_err(|error| OpError::Failed(error.to_string()))?;
            match frame {
                HostFrame::Waiting {
                    id: wait_id,
                    question,
                } if wait_id == id => {
                    asked = true;
                    waiting_notice(notices, &question);
                }
                HostFrame::Reply {
                    id: reply_id,
                    result,
                } if reply_id == id => {
                    let result: Result<Box<OpResult>, OpError> = result.into();
                    break result.map(|result| *result);
                }
                _ => {}
            }
        };
        finish(asked, result, notices)
    }
}

fn read_line<R: Read>(reader: &mut BufReader<R>) -> Result<String, OpError> {
    read_frame_line(reader)?.ok_or_else(|| OpError::Failed("kagan closed the connection".into()))
}

fn waiting_notice(notices: &mut impl Write, waiting: &str) {
    let shown: String = waiting
        .chars()
        .map(|ch| if matches!(ch, '\n' | '\t') { ' ' } else { ch })
        .filter(|ch| !kg_domain::unsafe_char(*ch))
        .collect();
    _ = writeln!(
        notices,
        "kg: waiting for the person to answer in kagan: {shown}"
    );
}

fn finish(
    asked: bool,
    result: Result<OpResult, OpError>,
    notices: &mut impl Write,
) -> Result<OpResult, OpError> {
    if asked && result.is_ok() {
        _ = writeln!(notices, "kg: the person answered in kagan.");
    }
    result
}

#[cfg(all(test, unix))]
mod tests {
    use std::{
        sync::Arc,
        time::{Duration, Instant},
    };

    use async_channel::Receiver;
    use kg_core::{CoreEventBus, CoreEventSubscription};
    use kg_domain::{Op, OpError, OpResult, ThreadId};
    use kg_protocol::{GridSnapshot, PROTOCOL_VERSION, ServerHello};

    use super::Client;
    use crate::socket::v1::{Host, HostSnapshot};

    type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

    fn local_server() -> Result<(
        tempfile::TempDir,
        std::ffi::OsString,
        crate::local_socket::Listener,
    )> {
        let dir = tempfile::tempdir()?;
        let location = crate::socket::location_in(dir.path())?;
        let name = crate::socket::name(&location)?.to_os_string();
        let listener = crate::socket::bind(&name)?
            .ok_or_else(|| std::io::Error::other("socket is already bound"))?;
        Ok((dir, location, listener))
    }

    #[test]
    fn probe_accepts_a_host_that_answers_the_handshake() -> Result<()> {
        let (_dir, location, listener) = local_server()?;
        crate::socket::serve(listener, |_, _, _| Ok(OpResult::Done));
        assert!(Client::probe_with_timeout(
            &location,
            Duration::from_secs(2)
        ));
        Ok(())
    }

    #[test]
    fn probe_refuses_a_hung_host_within_its_timeout() -> Result<()> {
        let (_dir, location, listener) = local_server()?;
        let listener = listener.into_std()?;
        let (accepted, ready) = std::sync::mpsc::channel();
        let (release, held) = std::sync::mpsc::channel::<()>();
        let server = std::thread::spawn(move || {
            let stream = listener.accept().ok();
            let _ = accepted.send(());
            let _ = held.recv();
            drop(stream);
        });
        let started = Instant::now();
        assert!(!Client::probe_with_timeout(
            &location,
            Duration::from_millis(100)
        ));
        assert!(started.elapsed() < Duration::from_secs(1));
        assert!(ready.recv_timeout(Duration::from_secs(1)).is_ok());
        drop(release);
        server.join().expect("server joined");
        Ok(())
    }

    struct OldHost;

    impl Host for OldHost {
        fn hello(&self) -> ServerHello {
            ServerHello {
                protocol: PROTOCOL_VERSION + 1,
                host_id: "old".into(),
                version: "0".into(),
                capabilities: Vec::new(),
            }
        }

        fn snapshot(&self) -> std::result::Result<HostSnapshot, OpError> {
            Ok(HostSnapshot {
                workspace: crate::tests::socket::empty_snapshot(0),
                pending: Vec::new(),
            })
        }

        fn subscribe(&self) -> std::result::Result<CoreEventSubscription, OpError> {
            Ok(CoreEventBus::new(1).subscribe())
        }

        fn dispatch(
            &self,
            _op: Op,
            _gone: &Receiver<()>,
            _waiting: &mut dyn FnMut(&str),
        ) -> std::result::Result<OpResult, OpError> {
            Ok(OpResult::Done)
        }

        fn grid(&self, _thread_id: &ThreadId) -> Option<GridSnapshot> {
            None
        }
    }

    #[test]
    fn probe_refuses_a_peer_that_refuses_the_session() -> Result<()> {
        let (_dir, location, listener) = local_server()?;
        crate::socket::serve_host(listener, Arc::new(OldHost));
        assert!(!Client::probe_with_timeout(
            &location,
            Duration::from_secs(2)
        ));
        Ok(())
    }
}
