use std::{
    io::{self, BufRead as _, BufReader, Write},
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use async_channel::Receiver;

use kg_domain::{Op, OpError, OpResult};
use serde::Deserialize;

#[cfg(test)]
pub(crate) use crate::local_socket::bind;
use crate::local_socket::{Listener, Stream};

const START_TIMEOUT: Duration = Duration::from_secs(10);

mod location;

#[cfg(test)]
pub(crate) use location::name;
#[cfg(not(test))]
use location::name;
#[cfg(all(not(test), unix))]
use location::{before_connect, effective_uid};
#[cfg(all(test, unix))]
pub(crate) use location::{before_connect, effective_uid, location_in};
pub(crate) use location::{location, non_empty, open};

#[derive(Deserialize)]
#[serde(untagged)]
enum Line {
    Waiting { waiting: String },
    Failed(OpError),
    Done(Box<OpResult>),
}

const CONNECTIONS: usize = 64;

const REQUESTS: usize = 16;

/// `handle` gets each op, a channel that closes when its connection does, and a way to tell the
/// client that the op waits for the person, with the question.
pub(crate) fn serve(
    listener: Listener,
    handle: impl Fn(Op, &Receiver<()>, &mut dyn FnMut(&str)) -> Result<OpResult, OpError>
    + Send
    + Sync
    + 'static,
) {
    let handle = Arc::new(handle);
    let serving = Arc::new(AtomicUsize::new(0));
    thread::spawn(move || {
        for stream in listener.incoming() {
            let handle = handle.clone();
            match stream {
                Ok(stream) => {
                    #[cfg(unix)]
                    if !peer_is_owner(&stream) {
                        continue;
                    }
                    if !admit(&serving) {
                        let _ = refuse(stream);
                        continue;
                    }
                    let serving = serving.clone();
                    thread::spawn(move || {
                        let _place = Place(serving);
                        if let Err(error) = answer(stream, &*handle) {
                            eprintln!("kg: connection failed: {error}");
                        }
                    });
                }
                Err(error) => eprintln!("kg: accept failed: {error}"),
            }
        }
    });
}

// The peer's effective user id must be ours: modes alone cannot keep another local user out.
#[cfg(unix)]
pub(crate) fn peer_is_owner(stream: &Stream) -> bool {
    stream
        .peer_creds()
        .ok()
        .and_then(|creds| creds.euid())
        .is_some_and(|uid| uid == effective_uid())
}

// Takes a place when one is free, so a client past the cap is refused instead of served.
fn admit(serving: &AtomicUsize) -> bool {
    if serving.fetch_add(1, Ordering::AcqRel) < CONNECTIONS {
        true
    } else {
        serving.fetch_sub(1, Ordering::AcqRel);
        false
    }
}

struct Place(Arc<AtomicUsize>);

impl Drop for Place {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

fn refuse(mut stream: Stream) -> io::Result<()> {
    let mut line = serde_json::to_vec(&OpError::Failed(format!(
        "kagan is handling {CONNECTIONS} connections already; try again"
    )))?;
    line.push(b'\n');
    stream.write_all(&line)
}

use crate::mcp::{CappedLine, read_capped_line};

// One request is one JSON line. A longer one is refused and its connection closed, so a client
// cannot make the app hold an unbounded line.
const LINE_MAX: u64 = 16 << 20;

// A reader thread sees the client leave while an op still waits for a person.
fn answer(
    stream: Stream,
    handle: &impl Fn(Op, &Receiver<()>, &mut dyn FnMut(&str)) -> Result<OpResult, OpError>,
) -> io::Result<()> {
    let stream = Arc::new(stream);
    let receive = Arc::clone(&stream);
    let mut send = &*stream;
    let (lines, incoming) = mpsc::sync_channel(REQUESTS);
    let (present, gone) = async_channel::bounded::<()>(1);
    thread::spawn(move || {
        let _present = present;
        let mut reader = BufReader::new(&*receive);
        while let Some(request) = read_capped_line(&mut reader, LINE_MAX, false).transpose() {
            let stop = !matches!(request, Ok(CappedLine::Text(_)));
            if lines.send(request).is_err() || stop {
                return;
            }
        }
    });
    for request in incoming {
        let reply = match request? {
            CappedLine::Text(line) => match serde_json::from_str::<Op>(&line) {
                Ok(op) => handle(op, &gone, &mut |question| {
                    let mut frame = serde_json::json!({ "waiting": question }).to_string();
                    frame.push('\n');
                    _ = send.write_all(frame.as_bytes());
                }),
                Err(error) => Err(OpError::Invalid(error.to_string())),
            },
            CappedLine::TooLong => Err(OpError::Invalid(format!(
                "the request is over {} MiB",
                LINE_MAX >> 20
            ))),
        };
        let mut out = match reply {
            Ok(result) => serde_json::to_vec(&result),
            Err(error) => serde_json::to_vec(&error),
        }?;
        out.push(b'\n');
        send.write_all(&out)?;
    }
    Ok(())
}

pub(crate) struct Client(BufReader<Stream>);

impl Client {
    pub(crate) fn connect(name: &std::ffi::OsStr) -> io::Result<Self> {
        Stream::connect(name).map(|stream| Self(BufReader::new(stream)))
    }

    /// Connects to the app listening at `location`, after checking a fallback folder there.
    pub(crate) fn open(location: &std::ffi::OsStr) -> io::Result<Self> {
        #[cfg(unix)]
        before_connect(location)?;
        Self::connect(name(location)?)
    }

    pub(crate) fn connect_or_start(safe_mode: bool) -> io::Result<Self> {
        let location = location()?;
        match Self::open(&location) {
            Ok(client) => return Ok(client),
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => return Err(error),
            Err(_) => {}
        }
        if non_empty(std::env::var_os("KG_NO_START")).is_some() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!(
                    "no kagan app is listening on {}; start it first",
                    location.to_string_lossy()
                ),
            ));
        }
        start_headless(&location, safe_mode)?;
        wait_for_socket(&location, START_TIMEOUT).map_err(|error| start_failed(&location, error))
    }

    pub(crate) fn call(&mut self, op: &Op) -> Result<OpResult, OpError> {
        self.call_to(op, &mut io::stderr())
    }

    /// Sends `op` and reads frames until its reply. A question is written to `notices` as it
    /// arrives, and an approved reply says so after it. Control characters are dropped from the
    /// question, since it can come from thread output or a plugin.
    pub(crate) fn call_to(
        &mut self,
        op: &Op,
        notices: &mut impl Write,
    ) -> Result<OpResult, OpError> {
        let mut out = serde_json::to_vec(op)?;
        out.push(b'\n');
        self.0.get_mut().write_all(&out)?;
        let mut asked = false;
        let result = loop {
            let mut line = String::new();
            if self.0.read_line(&mut line)? == 0 {
                return Err(OpError::Failed("kagan closed the connection".into()));
            }
            match serde_json::from_str(&line)? {
                Line::Waiting { waiting } => {
                    asked = true;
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
                Line::Done(result) => break Ok(*result),
                Line::Failed(error) => break Err(error),
            }
        };
        if asked && result.is_ok() {
            _ = writeln!(notices, "kg: the person answered in kagan.");
        }
        result
    }
}

pub(crate) fn wait_for_socket(location: &std::ffi::OsStr, timeout: Duration) -> io::Result<Client> {
    let deadline = Instant::now() + timeout;
    loop {
        match Client::open(location) {
            Ok(client) => return Ok(client),
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => return Err(error),
            Err(error) if Instant::now() > deadline => return Err(error),
            Err(_) => thread::sleep(Duration::from_millis(50)),
        }
    }
}

// The app we started may have died on the data folder lock, because another app holds it. Say so,
// rather than a plain timeout.
fn start_failed(location: &std::ffi::OsStr, error: io::Error) -> io::Error {
    let holder = crate::app::data_dir_from_env()
        .and_then(|dir| crate::app::folder_holder(&dir))
        .ok()
        .flatten();
    match holder {
        Some(holder) => io::Error::other(format!(
            "this data folder is in use by {holder}, and no app answers on {}",
            location.to_string_lossy()
        )),
        None => error,
    }
}

fn start_headless(location: &std::ffi::OsStr, safe_mode: bool) -> io::Result<()> {
    let mut command = Command::new(std::env::current_exe()?);
    if safe_mode {
        command.arg("--safe-mode");
    }
    command
        .arg("--headless")
        .env("KG_SOCKET", location)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::{CREATE_NO_WINDOW, DETACHED_PROCESS};
        crate::pipe::stop_inheriting_std_handles();
        std::os::windows::process::CommandExt::creation_flags(
            &mut command,
            DETACHED_PROCESS | CREATE_NO_WINDOW,
        );
    }
    command.spawn().map(drop)
}

#[cfg(test)]
mod tests {
    use super::{AtomicUsize, CONNECTIONS, Ordering, admit};

    #[test]
    fn a_connection_past_the_cap_is_refused() {
        let serving = AtomicUsize::new(0);
        for _ in 0..CONNECTIONS {
            assert!(admit(&serving));
        }
        assert!(!admit(&serving), "the next one waits");
        assert_eq!(
            serving.load(Ordering::Relaxed),
            CONNECTIONS,
            "a refusal gives its place back"
        );
    }
}
