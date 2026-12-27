use std::{
    fs,
    io::{self, Write as _},
    path::Path,
};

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
                write_private_new(&path, format!("{}\n", token.0).as_bytes())?;
                secure_private_file(&path)?;
                Ok(token)
            }
            Err(error) => Err(error),
        }
    }

    pub(crate) fn load(data_dir: &Path) -> io::Result<Self> {
        let path = data_dir.join(TOKEN_FILE);
        secure_private_file(&path)?;
        Self::parse(&fs::read_to_string(&path)?)
    }

    pub(crate) fn rotate(data_dir: &Path) -> io::Result<Self> {
        kg_core::private_data_folder(data_dir)?;
        let path = data_dir.join(TOKEN_FILE);
        let token = Self::generate()?;
        replace_private(&path, format!("{}\n", token.0).as_bytes())?;
        Ok(token)
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }

    fn generate() -> io::Result<Self> {
        Ok(Self(random_hex(TOKEN_BYTES)?))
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
        constant_time_eq(self.0.as_bytes(), candidate.unwrap_or_default().as_bytes())
    }
}

pub(crate) fn random_hex(bytes: usize) -> io::Result<String> {
    let mut buffer = vec![0_u8; bytes];
    getrandom::fill(&mut buffer).map_err(|error| io::Error::other(error.to_string()))?;
    Ok(kg_domain::hex::encode(&buffer))
}

pub(crate) fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    let mut diff = left.len() ^ right.len();
    for index in 0..left.len().max(right.len()) {
        let left_byte = left.get(index).copied().unwrap_or(0);
        let right_byte = right.get(index).copied().unwrap_or(0);
        diff |= usize::from(left_byte ^ right_byte);
    }
    diff == 0
}

fn write_private_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

pub(crate) fn secure_private_file(path: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("{} is not a regular file", path.display()),
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

pub(crate) fn replace_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() || !meta.is_file() => {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("{} is not a regular file", path.display()),
            ));
        }
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let name = path
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or("file");
    let temp = parent.join(format!(".{name}.{}.tmp", random_hex(8)?));
    if let Err(error) = write_private_new(&temp, bytes) {
        let _ = fs::remove_file(&temp);
        return Err(error);
    }
    if let Err(error) = fs::rename(&temp, path) {
        let _ = fs::remove_file(&temp);
        return Err(error);
    }
    secure_private_file(path)
}
