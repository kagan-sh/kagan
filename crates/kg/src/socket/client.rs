use std::{
    ffi::OsStr,
    io::{self, BufRead as _, BufReader, Write},
    net::{IpAddr, SocketAddr, TcpStream},
};

use kg_domain::{Op, OpError, OpResult};
use kg_protocol::{
    ClientFrame, ClientHello, ClientRole, HostFrame, MAX_FRAME_BYTES, PROTOCOL_VERSION,
    ServerHello, decode_line, encode_line,
};
use serde::Deserialize;

#[cfg(unix)]
use super::before_connect;
use super::host_listener::HostToken;
use super::name;
use crate::local_socket::Stream;
use crate::mcp::{CappedLine, read_capped_line};

const LINE_MAX: u64 = MAX_FRAME_BYTES as u64;

#[derive(Deserialize)]
#[serde(untagged)]
enum LocalLine {
    Waiting { waiting: String },
    Failed(OpError),
    Done(Box<OpResult>),
}

pub(crate) struct Client(Inner);

enum Inner {
    Local(BufReader<Stream>),
    Loopback(Loopback),
}

impl Client {
    pub(crate) fn connect(name: &OsStr) -> io::Result<Self> {
        Stream::connect(name).map(|stream| Self(Inner::Local(BufReader::new(stream))))
    }

    pub(crate) fn open(location: &OsStr) -> io::Result<Self> {
        #[cfg(unix)]
        before_connect(location)?;
        Self::connect(name(location)?)
    }

    pub(crate) fn connect_or_start(safe_mode: bool) -> io::Result<Self> {
        let location = super::location()?;
        match Self::open(&location) {
            Ok(client) => return Ok(client),
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => return Err(error),
            Err(_) => {}
        }
        if super::non_empty(std::env::var_os("KG_NO_START")).is_some() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!(
                    "no kagan app is listening on {}; start it first",
                    location.to_string_lossy()
                ),
            ));
        }
        super::start_headless(&location, safe_mode)?;
        super::wait_for_socket(&location, super::START_TIMEOUT)
            .map_err(|error| super::start_failed(&location, error))
    }

    pub(crate) fn connect_cli(safe_mode: bool, target: Option<&OsStr>) -> Result<Self, OpError> {
        match target {
            Some(target) => Self::connect_target(target),
            None => Self::connect_or_start(safe_mode).map_err(OpError::from),
        }
    }

    pub(crate) fn connect_target(target: &OsStr) -> Result<Self, OpError> {
        if let Some(addr) = tcp_target(target)? {
            return Loopback::connect(addr).map(|client| Self(Inner::Loopback(client)));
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
            Inner::Local(reader) => local_call(reader, op, notices),
            Inner::Loopback(client) => client.call(op, notices),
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
    if let Some(value) = super::non_empty(std::env::var_os("KG_HOST_TOKEN")) {
        let text = value
            .to_str()
            .ok_or_else(|| OpError::Invalid("KG_HOST_TOKEN must be UTF-8".into()))?;
        let token = text.trim();
        if !token.is_empty() {
            return Ok(token.to_owned());
        }
    }
    let data_dir =
        crate::app::data_dir_from_env().map_err(|error| OpError::Failed(format!("{error:#}")))?;
    HostToken::load(&data_dir)
        .map(|token| token.as_str().to_owned())
        .map_err(|error| {
            OpError::Failed(format!(
                "cannot read {}: {error}",
                data_dir.join("host.token").display()
            ))
        })
}

struct Loopback {
    reader: BufReader<TcpStream>,
    next_id: u64,
}

impl Loopback {
    fn connect(addr: SocketAddr) -> Result<Self, OpError> {
        let stream = TcpStream::connect(addr)
            .map_err(|error| OpError::Failed(format!("cannot connect to {addr}: {error}")))?;
        stream.set_nodelay(true)?;
        let mut client = Self {
            reader: BufReader::new(stream),
            next_id: 1,
        };
        client.handshake()?;
        Ok(client)
    }

    fn handshake(&mut self) -> Result<(), OpError> {
        let token = host_token()?;
        let hello = ClientHello {
            protocol: PROTOCOL_VERSION,
            role: ClientRole::Cli,
            token: Some(token),
            client: format!("kg/{}", env!("CARGO_PKG_VERSION")),
        };
        write_frame(&mut self.reader, &hello)?;
        let line = read_line(&mut self.reader)?;
        let server: ServerHello = match serde_json::from_str(&line) {
            Ok(server) => server,
            Err(_) => {
                return match serde_json::from_str::<OpError>(&line) {
                    Ok(error) => Err(error),
                    Err(_) => Err(OpError::Failed(format!("host refused the session: {line}"))),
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
        write_frame(
            &mut self.reader,
            &ClientFrame::Dispatch {
                id,
                op: Box::new(op.clone()),
            },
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

fn write_frame(
    reader: &mut BufReader<TcpStream>,
    frame: &impl serde::Serialize,
) -> Result<(), OpError> {
    let mut line = encode_line(frame).map_err(|error| OpError::Failed(error.to_string()))?;
    line.push('\n');
    let stream = reader.get_mut();
    stream.write_all(line.as_bytes())?;
    stream.flush()?;
    Ok(())
}

fn read_line(reader: &mut BufReader<TcpStream>) -> Result<String, OpError> {
    match read_capped_line(reader, LINE_MAX, false)? {
        Some(CappedLine::Text(line)) => Ok(line),
        Some(CappedLine::TooLong) => Err(OpError::Failed("host sent a frame over 16 MiB".into())),
        None => Err(OpError::Failed("kagan closed the connection".into())),
    }
}

fn local_call(
    reader: &mut BufReader<Stream>,
    op: &Op,
    notices: &mut impl Write,
) -> Result<OpResult, OpError> {
    let mut out = serde_json::to_vec(op)?;
    out.push(b'\n');
    reader.get_mut().write_all(&out)?;
    let mut asked = false;
    let result = loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 {
            return Err(OpError::Failed("kagan closed the connection".into()));
        }
        match serde_json::from_str(&line)? {
            LocalLine::Waiting { waiting } => {
                asked = true;
                waiting_notice(notices, &waiting);
            }
            LocalLine::Done(result) => break Ok(*result),
            LocalLine::Failed(error) => break Err(error),
        }
    };
    finish(asked, result, notices)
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
