use std::{
    ffi::OsStr,
    io::{self, Read, Write},
};

#[cfg(unix)]
use std::{
    os::unix::net::{UnixListener, UnixStream},
    path::Path,
};

#[cfg(windows)]
use std::{
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    ptr,
    sync::atomic::{AtomicBool, Ordering},
};

#[cfg(windows)]
use crate::pipe::SecurityDescriptor;

#[cfg(windows)]
use windows_sys::Win32::{
    Foundation::{
        ERROR_BROKEN_PIPE, ERROR_IO_PENDING, ERROR_NO_DATA, ERROR_OPERATION_ABORTED,
        ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, ERROR_PIPE_NOT_CONNECTED, FALSE, GENERIC_READ,
        GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE, TRUE,
    },
    Security::SECURITY_ATTRIBUTES,
    Storage::FileSystem::{
        CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED,
        FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, FlushFileBuffers,
        OPEN_EXISTING, PIPE_ACCESS_DUPLEX, ReadFile, SECURITY_IDENTIFICATION,
        SECURITY_SQOS_PRESENT, WriteFile,
    },
    System::{
        IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED},
        Pipes::{
            ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, NMPWAIT_WAIT_FOREVER,
            PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE,
            PIPE_UNLIMITED_INSTANCES, PIPE_WAIT, WaitNamedPipeW,
        },
        Threading::CreateEventW,
    },
};

#[cfg(unix)]
pub(crate) fn bind(name: &OsStr) -> io::Result<Option<Listener>> {
    if Stream::connect(name).is_ok() {
        return Ok(None);
    }
    UnixListener::bind(Path::new(name)).map(|listener| Some(Listener(listener)))
}

#[cfg(windows)]
pub(crate) fn bind(name: &OsStr) -> io::Result<Option<Listener>> {
    match Stream::connect(name) {
        Ok(_) => return Ok(None),
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => return Err(error),
        Err(_) => {}
    }
    let path = pipe_path(&name.encode_wide().collect::<Vec<_>>())?;
    let security = crate::pipe::current_user_only()?;
    let pending = create_instance(
        &path,
        &security,
        OVERLAPPED_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
    )?;
    Ok(Some(Listener {
        path,
        security,
        pending,
    }))
}

#[cfg(unix)]
#[derive(Debug)]
pub(crate) struct Listener(UnixListener);

#[cfg(unix)]
impl Listener {
    pub(crate) fn incoming(self) -> impl Iterator<Item = io::Result<Stream>> {
        let listener = self.0;
        std::iter::from_fn(move || Some(listener.accept().map(|(stream, _)| Stream(stream))))
    }
}

#[cfg(windows)]
#[derive(Debug)]
pub(crate) struct Listener {
    path: Vec<u16>,
    security: SecurityDescriptor,
    pending: OwnedHandle,
}

#[cfg(windows)]
impl Listener {
    pub(crate) fn incoming(mut self) -> impl Iterator<Item = io::Result<Stream>> {
        std::iter::from_fn(move || Some(self.accept()))
    }

    fn accept(&mut self) -> io::Result<Stream> {
        connect_named_pipe(&self.pending)?;
        let next = create_instance(&self.path, &self.security, OVERLAPPED_DUPLEX)?;
        let connected = std::mem::replace(&mut self.pending, next);
        Ok(Stream {
            handle: connected,
            closed: AtomicBool::new(false),
        })
    }
}

#[cfg(unix)]
pub(crate) struct Stream(UnixStream);

#[cfg(unix)]
impl Stream {
    pub(crate) fn connect(name: &OsStr) -> io::Result<Self> {
        UnixStream::connect(Path::new(name)).map(Self)
    }

    pub(crate) fn peer_creds(&self) -> io::Result<PeerCreds> {
        use std::os::unix::io::AsRawFd;

        peer_uid(self.0.as_raw_fd()).map(|euid| PeerCreds(Some(euid)))
    }

    pub(crate) fn shutdown(&self) {
        let _ = self.0.shutdown(std::net::Shutdown::Both);
    }
}

#[cfg(windows)]
pub(crate) struct Stream {
    handle: OwnedHandle,
    closed: AtomicBool,
}

#[cfg(windows)]
impl Stream {
    pub(crate) fn connect(name: &OsStr) -> io::Result<Self> {
        let path = pipe_path(&name.encode_wide().collect::<Vec<_>>())?;
        loop {
            // SAFETY: `path` is NUL-terminated; a successful CreateFileW handle is owned by the new stream.
            let handle = unsafe {
                let raw = CreateFileW(
                    path.as_ptr(),
                    GENERIC_READ | GENERIC_WRITE,
                    FILE_SHARE_READ | FILE_SHARE_WRITE,
                    ptr::null(),
                    OPEN_EXISTING,
                    SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION | FILE_FLAG_OVERLAPPED,
                    ptr::null_mut(),
                );
                if raw != INVALID_HANDLE_VALUE && !raw.is_null() {
                    Some(OwnedHandle::from_raw_handle(raw))
                } else {
                    None
                }
            };
            if let Some(handle) = handle {
                check_pipe_owner(&handle)?;
                return Ok(Self {
                    handle,
                    closed: AtomicBool::new(false),
                });
            }
            let error = io::Error::last_os_error();
            if !is_error(&error, ERROR_PIPE_BUSY) {
                if error.kind() == io::ErrorKind::PermissionDenied {
                    return Err(other_user());
                }
                return Err(error);
            }
            // SAFETY: `path` is NUL-terminated.
            if unsafe { WaitNamedPipeW(path.as_ptr(), NMPWAIT_WAIT_FOREVER) } == 0 {
                return Err(io::Error::last_os_error());
            }
        }
    }
}

impl Stream {
    #[cfg(windows)]
    pub(crate) fn shutdown(&self) {
        self.closed.store(true, Ordering::Release);
        // SAFETY: `self.handle` is an open pipe handle owned by this stream.
        unsafe { CancelIoEx(self.handle.as_raw_handle(), std::ptr::null()) };
    }

    #[cfg(unix)]
    fn read_inner(&self, buf: &mut [u8]) -> io::Result<usize> {
        let mut inner = &self.0;
        inner.read(buf)
    }

    #[cfg(unix)]
    fn write_inner(&self, buf: &[u8]) -> io::Result<usize> {
        let mut inner = &self.0;
        inner.write(buf)
    }

    #[cfg(unix)]
    fn flush_inner(&self) -> io::Result<()> {
        let mut inner = &self.0;
        inner.flush()
    }

    #[cfg(windows)]
    fn read_inner(&self, buf: &mut [u8]) -> io::Result<usize> {
        if self.closed.load(Ordering::Acquire) {
            return Ok(0);
        }
        read_pipe(&self.handle, buf)
    }

    #[cfg(windows)]
    fn write_inner(&self, buf: &[u8]) -> io::Result<usize> {
        write_pipe(&self.handle, buf)
    }

    #[cfg(windows)]
    fn flush_inner(&self) -> io::Result<()> {
        flush_pipe(&self.handle)
    }
}

macro_rules! stream_io {
    ($ty:ty) => {
        impl Read for $ty {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                self.read_inner(buf)
            }
        }

        impl Write for $ty {
            fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                self.write_inner(buf)
            }

            fn flush(&mut self) -> io::Result<()> {
                self.flush_inner()
            }
        }
    };
}

stream_io!(Stream);
stream_io!(&Stream);

#[cfg(unix)]
pub(crate) struct PeerCreds(Option<u32>);

#[cfg(unix)]
impl PeerCreds {
    pub(crate) fn euid(&self) -> Option<u32> {
        self.0
    }
}

#[cfg(unix)]
fn peer_uid(fd: std::os::fd::RawFd) -> io::Result<libc::uid_t> {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        let mut cred = libc::ucred {
            pid: 0,
            uid: 0,
            gid: 0,
        };
        let mut len = libc::socklen_t::try_from(std::mem::size_of::<libc::ucred>())
            .map_err(io::Error::other)?;
        // SAFETY: `fd` is this stream's open socket and `cred` and `len` are valid out pointers.
        if unsafe {
            libc::getsockopt(
                fd,
                libc::SOL_SOCKET,
                libc::SO_PEERCRED,
                (&raw mut cred).cast(),
                &raw mut len,
            )
        } == -1
        {
            return Err(io::Error::last_os_error());
        }
        Ok(cred.uid)
    }
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    {
        let mut uid: libc::uid_t = 0;
        let mut gid: libc::gid_t = 0;
        // SAFETY: `fd` is this stream's open socket and `uid` and `gid` are valid out pointers.
        if unsafe { libc::getpeereid(fd, &raw mut uid, &raw mut gid) } == -1 {
            return Err(io::Error::last_os_error());
        }
        Ok(uid)
    }
}

#[cfg(windows)]
const OVERLAPPED_DUPLEX: FILE_FLAGS_AND_ATTRIBUTES = PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED;

#[cfg(any(windows, test))]
fn pipe_path(name: &[u16]) -> io::Result<Vec<u16>> {
    if name.contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the socket name contains NUL",
        ));
    }
    let mut path: Vec<u16> = r"\\.\pipe\".encode_utf16().collect();
    path.extend_from_slice(name);
    path.push(0);
    Ok(path)
}

#[cfg(any(windows, test))]
fn check_owner(server: &str, current: &str) -> io::Result<()> {
    if server == current {
        Ok(())
    } else {
        Err(other_user())
    }
}

#[cfg(any(windows, test))]
fn other_user() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "the kagan pipe belongs to another user",
    )
}

#[cfg(windows)]
fn check_pipe_owner(handle: &OwnedHandle) -> io::Result<()> {
    let current = crate::pipe::current_user_sid()?;
    let server = server_user_sid(handle).map_err(|error| {
        io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("could not verify the kagan pipe's owner: {error}"),
        )
    })?;
    check_owner(&server, &current)
}

#[cfg(windows)]
fn server_user_sid(handle: &OwnedHandle) -> io::Result<String> {
    use windows_sys::Win32::System::Pipes::GetNamedPipeServerProcessId;
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

    // SAFETY: `handle` is a connected pipe; the pid and opened process handle are valid, and OwnedHandle closes the process.
    unsafe {
        let mut pid = 0_u32;
        if GetNamedPipeServerProcessId(handle.as_raw_handle(), &raw mut pid) == 0 {
            return Err(io::Error::last_os_error());
        }
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid);
        if process.is_null() {
            return Err(io::Error::last_os_error());
        }
        let process = OwnedHandle::from_raw_handle(process);
        crate::pipe::process_user_sid(process.as_raw_handle())
    }
}

#[cfg(windows)]
fn create_instance(
    path: &[u16],
    security: &SecurityDescriptor,
    open_mode: FILE_FLAGS_AND_ATTRIBUTES,
) -> io::Result<OwnedHandle> {
    let attributes = SECURITY_ATTRIBUTES {
        nLength: u32::try_from(std::mem::size_of::<SECURITY_ATTRIBUTES>())
            .map_err(io::Error::other)?,
        lpSecurityDescriptor: security.as_ptr(),
        bInheritHandle: 0,
    };
    // SAFETY: `path` is NUL-terminated, `open_mode` is a pipe mode, and `security` outlives the call.
    let handle = unsafe {
        CreateNamedPipeW(
            path.as_ptr(),
            open_mode,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            0,
            0,
            0,
            &raw const attributes,
        )
    };
    if handle == INVALID_HANDLE_VALUE || handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: CreateNamedPipeW returned a new handle owned by this listener.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

#[cfg(windows)]
struct Event(OwnedHandle);

#[cfg(windows)]
impl Event {
    fn new() -> io::Result<Self> {
        // SAFETY: null attributes and name are allowed; a manual-reset event starts unsignalled, and a new handle is owned by the event.
        let handle = unsafe {
            let handle = CreateEventW(ptr::null(), TRUE, FALSE, ptr::null());
            if handle.is_null() || handle == INVALID_HANDLE_VALUE {
                return Err(io::Error::last_os_error());
            }
            OwnedHandle::from_raw_handle(handle)
        };
        Ok(Self(handle))
    }

    fn raw(&self) -> HANDLE {
        self.0.as_raw_handle()
    }
}

#[cfg(windows)]
fn overlapped() -> io::Result<(OVERLAPPED, Event)> {
    let event = Event::new()?;
    let overlapped = OVERLAPPED {
        hEvent: event.raw(),
        ..OVERLAPPED::default()
    };
    Ok((overlapped, event))
}

#[cfg(windows)]
fn wait_operation(handle: HANDLE, overlapped: *const OVERLAPPED) -> io::Result<u32> {
    let mut transferred = 0u32;
    // SAFETY: `handle` is open and `overlapped` points to the pending operation on it.
    if unsafe { GetOverlappedResult(handle, overlapped, &raw mut transferred, 1) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(transferred)
}

#[cfg(windows)]
fn transfer_count(count: u32) -> io::Result<usize> {
    usize::try_from(count).map_err(io::Error::other)
}

#[cfg(windows)]
fn read_pipe(handle: &OwnedHandle, buf: &mut [u8]) -> io::Result<usize> {
    if buf.is_empty() {
        return Ok(0);
    }
    let len = u32::try_from(buf.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "the read is too large"))?;
    let raw = handle.as_raw_handle();
    let (mut overlapped, _event) = overlapped()?;
    let mut read = 0u32;
    // SAFETY: `raw` is open, `buf` is valid for `len` bytes, and `overlapped` and `read` outlive the call.
    let result = unsafe {
        ReadFile(
            raw,
            buf.as_mut_ptr(),
            len,
            &raw mut read,
            &raw mut overlapped,
        )
    };
    if result != 0 {
        return transfer_count(read);
    }
    let error = io::Error::last_os_error();
    if is_error(&error, ERROR_IO_PENDING) {
        return match wait_operation(raw, &raw const overlapped) {
            Ok(read) => transfer_count(read),
            Err(error) if is_eof(&error) => Ok(0),
            Err(error) => Err(error),
        };
    }
    if is_eof(&error) {
        return Ok(0);
    }
    Err(error)
}

#[cfg(windows)]
fn is_eof(error: &io::Error) -> bool {
    is_error(error, ERROR_BROKEN_PIPE) || is_error(error, ERROR_OPERATION_ABORTED)
}

#[cfg(windows)]
fn write_pipe(handle: &OwnedHandle, buf: &[u8]) -> io::Result<usize> {
    if buf.is_empty() {
        return Ok(0);
    }
    let len = u32::try_from(buf.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "the write is too large"))?;
    let raw = handle.as_raw_handle();
    let (mut overlapped, _event) = overlapped()?;
    let mut written = 0u32;
    // SAFETY: `raw` is open, `buf` is valid for `len` bytes, and `overlapped` and `written` outlive the call.
    let result = unsafe {
        WriteFile(
            raw,
            buf.as_ptr(),
            len,
            &raw mut written,
            &raw mut overlapped,
        )
    };
    if result != 0 {
        return transfer_count(written);
    }
    let error = io::Error::last_os_error();
    if is_error(&error, ERROR_IO_PENDING) {
        return transfer_count(wait_operation(raw, &raw const overlapped)?);
    }
    Err(error)
}

#[cfg(windows)]
fn flush_pipe(handle: &OwnedHandle) -> io::Result<()> {
    // SAFETY: `handle` is an open pipe handle owned by this stream.
    if unsafe { FlushFileBuffers(handle.as_raw_handle()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(windows)]
fn connect_named_pipe(handle: &OwnedHandle) -> io::Result<()> {
    let raw = handle.as_raw_handle();
    loop {
        let (mut overlapped, _event) = overlapped()?;
        // SAFETY: `raw` is an open pipe instance and `overlapped` outlives the call.
        let result = unsafe { ConnectNamedPipe(raw, &raw mut overlapped) };
        if result != 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        if is_error(&error, ERROR_PIPE_CONNECTED) {
            return Ok(());
        }
        if is_error(&error, ERROR_IO_PENDING) {
            if let Err(error) = wait_operation(raw, &raw const overlapped) {
                if is_error(&error, ERROR_PIPE_CONNECTED) {
                    return Ok(());
                }
                if !is_error(&error, ERROR_NO_DATA) {
                    return Err(error);
                }
            } else {
                return Ok(());
            }
        } else if !is_error(&error, ERROR_NO_DATA) {
            return Err(error);
        }
        // SAFETY: `raw` is an open pipe instance owned by this listener.
        if unsafe { DisconnectNamedPipe(raw) } == 0 {
            let reset = io::Error::last_os_error();
            if !is_error(&reset, ERROR_PIPE_NOT_CONNECTED) {
                return Err(reset);
            }
        }
    }
}

#[cfg(windows)]
fn is_error(error: &io::Error, code: u32) -> bool {
    error.raw_os_error().and_then(|raw| u32::try_from(raw).ok()) == Some(code)
}

#[cfg(test)]
mod tests {
    use super::{check_owner, io, pipe_path};

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    #[test]
    fn pipe_path_prefixes_the_pipe_namespace_and_refuses_nul() {
        assert_eq!(
            pipe_path(&wide("kagan-test")).unwrap(),
            wide("\\\\.\\pipe\\kagan-test\0")
        );
        let error = pipe_path(&[u16::from(b'a'), 0]).expect_err("a pipe name cannot contain NUL");
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn a_pipe_owned_by_another_user_is_refused() {
        assert!(check_owner("S-1-5-21-1", "S-1-5-21-1").is_ok());
        let error = check_owner("S-1-5-21-1", "S-1-5-21-2")
            .expect_err("another local user's pipe is refused");
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    }
}
