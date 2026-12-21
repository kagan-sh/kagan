use std::{
    fs,
    io::{self, Write as _},
    net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener},
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicUsize},
    thread,
};

use super::{Place, admit, v1};

const TOKEN_FILE: &str = "host.token";
const TOKEN_BYTES: usize = 32;
const TOKEN_LEN: usize = TOKEN_BYTES * 2;

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct HostToken(String);

impl std::fmt::Debug for HostToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("HostToken([redacted])")
    }
}

impl HostToken {
    pub(crate) fn load_or_create(data_dir: &Path) -> io::Result<Self> {
        kg_core::private_data_folder(data_dir)?;
        let path = data_dir.join(TOKEN_FILE);
        match fs::symlink_metadata(&path) {
            Ok(_) => Self::load(data_dir),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let token = Self::generate()?;
                write_new(&path, &token.0)?;
                let meta = fs::symlink_metadata(&path)?;
                secure(&path, &meta)?;
                Ok(token)
            }
            Err(error) => Err(error),
        }
    }

    pub(crate) fn load(data_dir: &Path) -> io::Result<Self> {
        let path = data_dir.join(TOKEN_FILE);
        let meta = fs::symlink_metadata(&path)?;
        secure(&path, &meta)?;
        Self::parse(&fs::read_to_string(&path)?)
    }

    pub(crate) fn rotate(data_dir: &Path) -> io::Result<Self> {
        kg_core::private_data_folder(data_dir)?;
        let path = data_dir.join(TOKEN_FILE);
        check_replaceable(&path)?;
        let token = Self::generate()?;
        let mut suffix = [0_u8; 8];
        getrandom::fill(&mut suffix).map_err(|error| io::Error::other(error.to_string()))?;
        let temp = data_dir.join(format!(
            ".{TOKEN_FILE}.{}.tmp",
            kg_domain::hex::encode(&suffix)
        ));
        if let Err(error) = write_new(&temp, &token.0) {
            let _ = fs::remove_file(&temp);
            return Err(error);
        }
        if let Err(error) = fs::rename(&temp, &path) {
            let _ = fs::remove_file(&temp);
            return Err(error);
        }
        let meta = fs::symlink_metadata(&path)?;
        secure(&path, &meta)?;
        Ok(token)
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }

    fn generate() -> io::Result<Self> {
        let mut bytes = [0_u8; TOKEN_BYTES];
        getrandom::fill(&mut bytes).map_err(|error| io::Error::other(error.to_string()))?;
        Ok(Self(kg_domain::hex::encode(&bytes)))
    }

    fn parse(raw: &str) -> io::Result<Self> {
        let text = raw.trim();
        if text.len() != TOKEN_LEN || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "host.token must hold 64 hex characters",
            ));
        }
        Ok(Self(text.to_owned()))
    }

    pub(crate) fn matches(&self, candidate: Option<&str>) -> bool {
        let candidate = candidate.unwrap_or_default().as_bytes();
        let expected = self.0.as_bytes();
        let mut diff = candidate.len() ^ expected.len();
        for index in 0..TOKEN_LEN {
            let left = expected.get(index).copied().unwrap_or(0);
            let right = candidate.get(index).copied().unwrap_or(0);
            diff |= usize::from(left ^ right);
        }
        diff == 0
    }
}

fn write_new(path: &Path, token: &str) -> io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    writeln!(file, "{token}")?;
    file.sync_all()
}

fn check_replaceable(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() || !meta.is_file() => Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "host.token is not a regular file",
        )),
        Ok(_) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn secure(path: &Path, meta: &fs::Metadata) -> io::Result<()> {
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "host.token is not a regular file",
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;

        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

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

pub(crate) fn serve_loopback(listener: TcpListener, host: Arc<dyn v1::Host>, data_dir: PathBuf) {
    let serving = Arc::new(AtomicUsize::new(0));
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
                    let data_dir = data_dir.clone();
                    thread::spawn(move || {
                        let _place = Place(serving);
                        let token = match HostToken::load(&data_dir) {
                            Ok(token) => token,
                            Err(error) => {
                                eprintln!("kg: host connection failed: {error}");
                                return;
                            }
                        };
                        if let Err(error) = v1::accept_tcp(stream, &host, &token) {
                            eprintln!("kg: host connection failed: {error}");
                        }
                    });
                }
                Err(error) => eprintln!("kg: host accept failed: {error}"),
            }
        }
    });
}

pub(crate) fn start(data_dir: &Path, port: u16, host: Arc<dyn v1::Host>) -> io::Result<SocketAddr> {
    HostToken::load_or_create(data_dir)?;
    let listener = bind_loopback(port)?;
    let addr = listener.local_addr()?;
    serve_loopback(listener, host, data_dir.to_path_buf());
    Ok(addr)
}
