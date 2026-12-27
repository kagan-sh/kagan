use std::{
    ffi::OsStr,
    io::{self, BufReader, Read, Write},
    net::{IpAddr, SocketAddr, TcpStream},
    time::Duration,
};

use kg_domain::{Op, OpError, OpResult};
use kg_protocol::{
    Capabilities, ClientHello, ClientRole, HostFrame, PROTOCOL_VERSION, ServerHello, decode_line,
    read_frame_line, write_frame_line,
};
use serde::Serialize;

#[cfg(unix)]
use super::before_connect;
use super::host_token::HostToken;
use super::name;
use crate::data_folder::{data_dir_from_env, non_empty};
use crate::local_socket::Stream;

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
    Loopback(Session<TcpStream>),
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

    fn greet(&mut self) -> Result<(), OpError> {
        match &mut self.0 {
            Inner::Local { session, connected } => {
                if !*connected {
                    session.handshake(None)?;
                    *connected = true;
                }
                Ok(())
            }
            Inner::Loopback(_) => Ok(()),
        }
    }

    pub(crate) fn connect_target(target: &OsStr) -> Result<Self, OpError> {
        if let Some(addr) = tcp_target(target)? {
            let stream = TcpStream::connect(addr)
                .map_err(|error| OpError::Failed(format!("cannot connect to {addr}: {error}")))?;
            stream.set_nodelay(true)?;
            let mut session = Session::new(BufReader::new(stream));
            session.handshake(Some(host_token()?))?;
            return Ok(Self(Inner::Loopback(session)));
        }
        Self::open(target).map_err(OpError::from)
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
}

impl<R: Read + Write> Session<R> {
    fn new(reader: BufReader<R>) -> Self {
        Self { reader, next_id: 1 }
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
        Ok(())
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
    use std::io::{BufRead as _, BufReader, Write as _};
    use std::time::{Duration, Instant};

    use kg_domain::OpResult;
    use kg_protocol::{PROTOCOL_VERSION, ServerHello, encode_line};

    use super::Client;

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
        let (accepted, ready) = std::sync::mpsc::channel();
        let (release, held) = std::sync::mpsc::channel::<()>();
        std::thread::spawn(move || {
            let stream = listener.incoming().next().and_then(std::result::Result::ok);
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
        Ok(())
    }

    #[test]
    fn probe_refuses_a_peer_that_refuses_the_session() -> Result<()> {
        let (_dir, location, listener) = local_server()?;
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { continue };
                let mut reader = BufReader::new(&stream);
                let mut line = String::new();
                let _ = reader.read_line(&mut line);
                let Ok(mut out) = encode_line(&ServerHello {
                    protocol: PROTOCOL_VERSION + 1,
                    host_id: "old".into(),
                    version: "0".into(),
                    capabilities: Vec::new(),
                    capabilities_v2: None,
                }) else {
                    continue;
                };
                out.push('\n');
                let mut writer = &stream;
                let _ = writer.write_all(out.as_bytes());
            }
        });
        assert!(!Client::probe_with_timeout(
            &location,
            Duration::from_secs(2)
        ));
        Ok(())
    }
}
