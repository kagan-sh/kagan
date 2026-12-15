use std::{
    borrow::Cow,
    ffi::OsStr,
    io::{self, Read, Write},
};

#[cfg(unix)]
use std::{
    os::unix::net::{UnixListener, UnixStream},
    path::{Path, PathBuf},
};

#[cfg(windows)]
use std::{
    fs::File,
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, OwnedHandle},
    },
    ptr,
};

#[cfg(windows)]
use crate::pipe::SecurityDescriptor;

#[cfg(windows)]
use windows_sys::Win32::{
    Foundation::{
        ERROR_NO_DATA, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, ERROR_PIPE_NOT_CONNECTED,
        GENERIC_READ, GENERIC_WRITE, INVALID_HANDLE_VALUE,
    },
    Security::SECURITY_ATTRIBUTES,
    Storage::FileSystem::{
        CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING, PIPE_ACCESS_DUPLEX,
        SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT,
    },
    System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, NMPWAIT_WAIT_FOREVER,
        PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES,
        PIPE_WAIT, WaitNamedPipeW,
    },
};

#[cfg(unix)]
#[derive(Debug)]
pub(crate) struct Name<'a>(Cow<'a, Path>);

#[cfg(windows)]
#[derive(Debug)]
pub(crate) struct Name<'a>(Cow<'a, OsStr>);

impl Name<'static> {
    #[cfg(unix)]
    pub(crate) fn from_os(location: &OsStr) -> Self {
        Self(Cow::Owned(PathBuf::from(location)))
    }

    #[cfg(windows)]
    pub(crate) fn from_os(location: &OsStr) -> Self {
        Self(Cow::Owned(location.to_os_string()))
    }
}

impl Name<'_> {
    pub(crate) fn borrow(&self) -> Name<'_> {
        Name(Cow::Borrowed(self.0.as_ref()))
    }
}

#[cfg(unix)]
pub(crate) fn bind(name: Name<'_>) -> io::Result<Option<Listener>> {
    if Stream::connect(name.borrow()).is_ok() {
        return Ok(None);
    }
    let Name(path) = name;
    UnixListener::bind(path.as_ref()).map(|listener| Some(Listener(listener)))
}

#[cfg(windows)]
pub(crate) fn bind(name: Name<'_>) -> io::Result<Option<Listener>> {
    if Stream::connect(name.borrow()).is_ok() {
        return Ok(None);
    }
    let Name(name) = name;
    let path = pipe_path(&name)?;
    let security = crate::pipe::current_user_only()?;
    let pending = create_instance(&path, &security)?;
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
        let next = create_instance(&self.path, &self.security)?;
        let connected = std::mem::replace(&mut self.pending, next);
        Ok(Stream(File::from(connected)))
    }
}

#[cfg(unix)]
pub(crate) struct Stream(UnixStream);

#[cfg(unix)]
impl Stream {
    pub(crate) fn connect(name: Name<'_>) -> io::Result<Self> {
        let Name(path) = name;
        UnixStream::connect(path.as_ref()).map(Self)
    }

    pub(crate) fn peer_creds(&self) -> io::Result<PeerCreds> {
        use std::os::unix::io::AsRawFd;

        peer_uid(self.0.as_raw_fd()).map(|euid| PeerCreds(Some(euid)))
    }
}

#[cfg(windows)]
pub(crate) struct Stream(File);

#[cfg(windows)]
impl Stream {
    pub(crate) fn connect(name: Name<'_>) -> io::Result<Self> {
        let Name(name) = name;
        let path = pipe_path(&name)?;
        loop {
            // SAFETY: `path` is NUL-terminated and null attributes are allowed for a client.
            let handle = unsafe {
                CreateFileW(
                    path.as_ptr(),
                    GENERIC_READ | GENERIC_WRITE,
                    FILE_SHARE_READ | FILE_SHARE_WRITE,
                    ptr::null(),
                    OPEN_EXISTING,
                    SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                    ptr::null_mut(),
                )
            };
            if handle != INVALID_HANDLE_VALUE && !handle.is_null() {
                // SAFETY: CreateFileW returned a new handle owned by this stream.
                let handle = unsafe { OwnedHandle::from_raw_handle(handle) };
                return Ok(Self(File::from(handle)));
            }
            let error = io::Error::last_os_error();
            if !is_error(&error, ERROR_PIPE_BUSY) {
                return Err(error);
            }
            // SAFETY: `path` is NUL-terminated.
            if unsafe { WaitNamedPipeW(path.as_ptr(), NMPWAIT_WAIT_FOREVER) } == 0 {
                return Err(io::Error::last_os_error());
            }
        }
    }
}

macro_rules! forward_stream {
    () => {
        impl Read for Stream {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                self.0.read(buf)
            }
        }

        impl Read for &Stream {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                let mut inner = &self.0;
                inner.read(buf)
            }
        }

        impl Write for Stream {
            fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                self.0.write(buf)
            }

            fn flush(&mut self) -> io::Result<()> {
                self.0.flush()
            }
        }

        impl Write for &Stream {
            fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                let mut inner = &self.0;
                inner.write(buf)
            }

            fn flush(&mut self) -> io::Result<()> {
                let mut inner = &self.0;
                inner.flush()
            }
        }
    };
}

#[cfg(unix)]
forward_stream!();

#[cfg(windows)]
forward_stream!();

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
fn pipe_path(name: &OsStr) -> io::Result<Vec<u16>> {
    if name.encode_wide().any(|unit| unit == 0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the socket name contains NUL",
        ));
    }
    let mut path: Vec<u16> = OsStr::new(r"\\.\pipe\").encode_wide().collect();
    path.extend(name.encode_wide());
    path.push(0);
    Ok(path)
}

#[cfg(windows)]
fn create_instance(path: &[u16], security: &SecurityDescriptor) -> io::Result<OwnedHandle> {
    let attributes = SECURITY_ATTRIBUTES {
        nLength: u32::try_from(std::mem::size_of::<SECURITY_ATTRIBUTES>())
            .map_err(io::Error::other)?,
        lpSecurityDescriptor: security.as_ptr(),
        bInheritHandle: 0,
    };
    // SAFETY: `path` is NUL-terminated and `security` outlives the call.
    let handle = unsafe {
        CreateNamedPipeW(
            path.as_ptr(),
            PIPE_ACCESS_DUPLEX,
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
fn connect_named_pipe(handle: &OwnedHandle) -> io::Result<()> {
    loop {
        // SAFETY: `handle` is an open pipe instance owned by this listener.
        if unsafe { ConnectNamedPipe(handle.as_raw_handle(), ptr::null_mut()) } != 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        if is_error(&error, ERROR_PIPE_CONNECTED) {
            return Ok(());
        }
        if !is_error(&error, ERROR_NO_DATA) {
            return Err(error);
        }
        // SAFETY: `handle` is an open pipe instance owned by this listener.
        if unsafe { DisconnectNamedPipe(handle.as_raw_handle()) } == 0 {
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
