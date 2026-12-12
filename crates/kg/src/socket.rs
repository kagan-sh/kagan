use std::{
    io::{self, BufRead, BufReader, Read, Write},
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

use interprocess::local_socket::{Listener, ListenerOptions, Name, Stream, prelude::*};
use kg_domain::{Op, OpError, OpResult};
use serde::Deserialize;

const START_TIMEOUT: Duration = Duration::from_secs(10);

#[cfg(unix)]
use kg_domain::SOCKET_PATH_MAX;

pub(crate) fn non_empty(value: Option<std::ffi::OsString>) -> Option<std::ffi::OsString> {
    value.filter(|value| !value.is_empty())
}

fn socket_id(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};

    hex::encode(Sha256::digest(bytes))
}

#[cfg(unix)]
fn os_bytes(value: &std::ffi::OsStr) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;
    value.as_bytes().to_vec()
}

#[cfg(windows)]
fn os_bytes(value: &std::ffi::OsStr) -> Vec<u8> {
    use std::os::windows::ffi::OsStrExt;
    value.encode_wide().flat_map(u16::to_le_bytes).collect()
}

/// Where the socket is: `KG_SOCKET` when set, else beside `KG_DATA_DIR` when that is set, else
/// the default place for this user.
#[cfg(unix)]
pub(crate) fn location() -> io::Result<std::ffi::OsString> {
    use std::path::PathBuf;

    if let Some(socket) = non_empty(std::env::var_os("KG_SOCKET")) {
        return Ok(socket);
    }
    if let Some(data) = non_empty(std::env::var_os("KG_DATA_DIR")) {
        let data = std::path::absolute(data)?;
        return Ok(socket_beside(&data));
    }
    let dir = if let Some(runtime) = non_empty(std::env::var_os("XDG_RUNTIME_DIR")) {
        PathBuf::from(runtime).join("kagan")
    } else {
        let home = non_empty(std::env::var_os("HOME"))
            .map(PathBuf::from)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "HOME is not set"))?;
        if cfg!(target_os = "macos") {
            home.join("Library/Application Support/kagan")
        } else {
            non_empty(std::env::var_os("XDG_DATA_HOME"))
                .map_or_else(|| home.join(".local/share"), PathBuf::from)
                .join("kagan")
        }
    };
    location_in(&dir)
}

#[cfg(unix)]
fn socket_beside(dir: &std::path::Path) -> std::ffi::OsString {
    let direct = dir.join("kg.sock");
    if direct.as_os_str().len() <= SOCKET_PATH_MAX {
        return direct.into_os_string();
    }
    let id = socket_id(&os_bytes(dir.as_os_str()));
    format!("/tmp/kagan-{id}/kg.sock").into()
}

#[cfg(unix)]
pub(crate) fn ensure_directory(dir: &std::path::Path) -> io::Result<()> {
    use std::{
        fs,
        os::unix::fs::{DirBuilderExt, PermissionsExt},
    };

    if dir.is_dir() {
        return Ok(());
    }
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    Ok(())
}

#[cfg(unix)]
pub(crate) fn location_in(dir: &std::path::Path) -> io::Result<std::ffi::OsString> {
    use std::{fs, os::unix::fs::PermissionsExt};

    ensure_directory(dir)?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    Ok(dir.join("kg.sock").into_os_string())
}

#[cfg(unix)]
pub(crate) fn name(location: &std::ffi::OsStr) -> io::Result<Name<'static>> {
    use interprocess::local_socket::{GenericFilePath, ToFsName};

    if location.len() > SOCKET_PATH_MAX {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "the socket path is {} bytes and the limit is {SOCKET_PATH_MAX}; set KG_SOCKET to a shorter path",
                location.len()
            ),
        ));
    }
    std::path::Path::new(location)
        .to_path_buf()
        .to_fs_name::<GenericFilePath>()
}

#[cfg(windows)]
pub(crate) fn location() -> io::Result<std::ffi::OsString> {
    if let Some(socket) = non_empty(std::env::var_os("KG_SOCKET")) {
        return Ok(socket);
    }
    if let Some(data) = non_empty(std::env::var_os("KG_DATA_DIR")) {
        let data = std::path::absolute(data)?;
        return Ok(format!("kagan-{}", socket_id(&os_bytes(data.as_os_str()))).into());
    }
    let user = std::env::var("USERNAME").unwrap_or_default();
    Ok(format!("kagan-{user}").into())
}

#[cfg(windows)]
pub(crate) fn name(location: &std::ffi::OsStr) -> io::Result<Name<'static>> {
    use interprocess::local_socket::{GenericNamespaced, ToNsName};

    location.to_os_string().to_ns_name::<GenericNamespaced>()
}

/// Checks a `/tmp/kagan-<id>` folder before a client connects to it.
#[cfg(unix)]
pub(crate) fn before_connect(location: &std::ffi::OsStr) -> io::Result<()> {
    trust_fallback(std::path::Path::new(location))
}

/// Listens on `location`. A leftover socket file is removed only when it is a socket we own,
/// inside a folder we own. Anything else is left in place.
pub(crate) fn open(location: &std::ffi::OsStr) -> io::Result<Option<Listener>> {
    #[cfg(unix)]
    {
        open_unix(location)
    }
    #[cfg(not(unix))]
    bind(name(location)?)
}

#[cfg(unix)]
fn open_unix(location: &std::ffi::OsStr) -> io::Result<Option<Listener>> {
    use std::os::unix::fs::PermissionsExt as _;

    let path = std::path::Path::new(location);
    if fallback_socket(path) {
        trust_fallback(path)?;
    } else if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        socket_folder(parent)?;
    }
    let bound = name(location)?;
    if Stream::connect(bound.borrow()).is_ok() {
        return Ok(None);
    }
    reclaim_stale(path)?;
    let listener = {
        let _umask = Umask::owner_only();
        bind(bound)?
    };
    if listener.is_some() {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(listener)
}

// A socket the person named under the data folder must sit in a folder only this user can open.
// The folder is created when it is missing; an existing one is checked, because a folder another
// user can list is a folder another user can connect into. The data folder's own mode is the data
// folder's job, so a socket derived from `KG_DATA_DIR` is not checked here.
#[cfg(unix)]
fn socket_folder(parent: &std::path::Path) -> io::Result<()> {
    ensure_directory(parent)?;
    if non_empty(std::env::var_os("KG_SOCKET")).is_none() {
        return Ok(());
    }
    let Some(data) = non_empty(std::env::var_os("KG_DATA_DIR")) else {
        return Ok(());
    };
    let data = std::path::absolute(data)?;
    if std::path::absolute(parent)?.starts_with(&data) {
        private_dir(&std::fs::symlink_metadata(parent)?)?;
    }
    Ok(())
}

#[cfg(unix)]
fn fallback_socket(path: &std::path::Path) -> bool {
    path.file_name().is_some_and(|name| name == "kg.sock")
        && path.parent().is_some_and(fallback_dir)
}

#[cfg(unix)]
fn fallback_dir(dir: &std::path::Path) -> bool {
    let Some(name) = dir.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    dir.parent() == Some(std::path::Path::new("/tmp"))
        && name.starts_with("kagan-")
        && name.len() == "kagan-".len() + 64
}

#[cfg(unix)]
fn trust_fallback(path: &std::path::Path) -> io::Result<()> {
    if !fallback_socket(path) {
        return Ok(());
    }
    let Some(dir) = path.parent() else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "socket has no folder",
        ));
    };
    match std::fs::symlink_metadata(dir) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => create_private(dir),
        Err(error) => Err(error),
        Ok(meta) => private_dir(&meta),
    }
}

#[cfg(unix)]
fn create_private(dir: &std::path::Path) -> io::Result<()> {
    use std::{
        fs,
        os::unix::fs::{DirBuilderExt, PermissionsExt},
    };

    let created = {
        let _umask = Umask::owner_only();
        fs::DirBuilder::new().mode(0o700).create(dir)
    };
    match created {
        Ok(()) => {
            fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
            private_dir(&fs::symlink_metadata(dir)?)
        }
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            private_dir(&fs::symlink_metadata(dir)?)
        }
        Err(error) => Err(error),
    }
}

#[cfg(unix)]
fn private_dir(metadata: &std::fs::Metadata) -> io::Result<()> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    if metadata.file_type().is_symlink()
        || !metadata.is_dir()
        || metadata.uid() != effective_uid()
        || metadata.permissions().mode() & 0o777 != 0o700
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the socket folder is not private",
        ));
    }
    Ok(())
}

#[cfg(unix)]
fn reclaim_stale(path: &std::path::Path) -> io::Result<()> {
    use std::os::unix::fs::{FileTypeExt, MetadataExt};

    let meta = match std::fs::symlink_metadata(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
        Ok(meta) => meta,
    };
    let kind = meta.file_type();
    if kind.is_symlink() || !kind.is_socket() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "kg.sock is not a socket",
        ));
    }
    if meta.uid() != effective_uid() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "kg.sock is owned by someone else",
        ));
    }
    // A bare `kg.sock` has an empty parent. The working directory is that folder.
    let dir = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."));
    let dir_meta = std::fs::symlink_metadata(dir)?;
    if dir_meta.file_type().is_symlink() || !dir_meta.is_dir() || dir_meta.uid() != effective_uid()
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the socket folder is not ours",
        ));
    }
    if fallback_dir(dir) {
        private_dir(&dir_meta)?;
    }
    std::fs::remove_file(path)
}

#[cfg(unix)]
pub(crate) fn effective_uid() -> u32 {
    // SAFETY: `geteuid` only reads this process's credential and cannot fail.
    unsafe { libc::geteuid() }
}

#[cfg(unix)]
struct Umask(libc::mode_t);

#[cfg(unix)]
impl Umask {
    fn owner_only() -> Self {
        // SAFETY: `umask` is process-wide. This sets and returns the previous mask, and Drop restores it before anything else is created.
        Self(unsafe { libc::umask(0o077) })
    }
}

#[cfg(unix)]
impl Drop for Umask {
    fn drop(&mut self) {
        // SAFETY: restores the mask that the matching constructor replaced.
        unsafe { libc::umask(self.0) };
    }
}

pub(crate) fn bind(name: Name<'_>) -> io::Result<Option<Listener>> {
    if Stream::connect(name.borrow()).is_ok() {
        return Ok(None);
    }
    let options = ListenerOptions::new().name(name).try_overwrite(false);
    #[cfg(windows)]
    let options = interprocess::os::windows::local_socket::ListenerOptionsExt::security_descriptor(
        options,
        crate::pipe::current_user_only()?,
    );
    options.create_sync().map(Some)
}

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

// One request is one JSON line. A longer one is refused and its connection closed, so a client
// cannot make the app hold an unbounded line.
const LINE_MAX: u64 = 16 << 20;

pub(crate) enum CappedLine {
    Text(String),
    TooLong,
}

pub(crate) fn read_capped_line(
    reader: &mut impl BufRead,
    max: u64,
    discard_overflow: bool,
) -> io::Result<Option<CappedLine>> {
    let mut line = Vec::new();
    if reader.by_ref().take(max + 1).read_until(b'\n', &mut line)? == 0 {
        return Ok(None);
    }
    if line.len() as u64 > max && !line.ends_with(b"\n") {
        if discard_overflow {
            loop {
                let mut chunk = Vec::new();
                let read = reader.by_ref().take(8192).read_until(b'\n', &mut chunk)?;
                if read == 0 || chunk.ends_with(b"\n") {
                    break;
                }
            }
        }
        return Ok(Some(CappedLine::TooLong));
    }
    if line.ends_with(b"\n") {
        line.pop();
        if line.ends_with(b"\r") {
            line.pop();
        }
    }
    String::from_utf8(line)
        .map(|line| Some(CappedLine::Text(line)))
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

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
    pub(crate) fn connect(name: Name<'_>) -> io::Result<Self> {
        Stream::connect(name).map(|stream| Self(BufReader::new(stream)))
    }

    /// Connects to the app listening at `location`, after checking a fallback folder there.
    pub(crate) fn open(location: &std::ffi::OsStr) -> io::Result<Self> {
        #[cfg(unix)]
        before_connect(location)?;
        Self::connect(name(location)?)
    }

    pub(crate) fn connect_or_start() -> io::Result<Self> {
        let location = location()?;
        if let Ok(client) = Self::open(&location) {
            return Ok(client);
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
        start_headless(&location)?;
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

fn start_headless(location: &std::ffi::OsStr) -> io::Result<()> {
    let mut command = Command::new(std::env::current_exe()?);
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
