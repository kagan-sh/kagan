use std::collections::BTreeSet;
use std::path::{Component, Path};

use kg_domain::PluginId;
use serde::{Deserialize, Serialize};

use super::Error;

pub(crate) const LOCAL_FETCH_CAP: usize = 8;
pub(crate) const MAX_SIDECAR: usize = 4;
pub(crate) const MAX_SIDECAR_PORTS: usize = 8;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Powers {
    pub(crate) run: Vec<Program>,
    pub(crate) fetch: Vec<Fetch>,
    pub(crate) downloads: Vec<Download>,
    pub(crate) clipboard: Clipboard,
    pub(crate) areas: BTreeSet<Area>,
    pub(crate) read: Vec<String>,
    #[serde(default, rename = "openUrl")]
    pub(crate) open_url: bool,
    pub(crate) calls: BTreeSet<PluginId>,
    pub(crate) sidecar: Vec<Sidecar>,
}

impl Powers {
    pub(crate) fn within(&self, approved: &Self) -> bool {
        self.run
            .iter()
            .all(|asked| approved.run.iter().any(|had| asked.within(had)))
            && self
                .sidecar
                .iter()
                .all(|asked| approved.sidecar.iter().any(|had| asked.within(had)))
            && self.fetch.iter().all(|asked| {
                approved.fetch.iter().any(|had| {
                    had.host.eq_ignore_ascii_case(&asked.host)
                        && asked.methods.is_subset(&had.methods)
                })
            })
            && self.downloads.iter().all(|asked| {
                approved.downloads.iter().any(|had| {
                    had.host.eq_ignore_ascii_case(&asked.host) && asked.max_bytes <= had.max_bytes
                })
            })
            && (!self.clipboard.read || approved.clipboard.read)
            && (!self.clipboard.write || approved.clipboard.write)
            && (!self.open_url || approved.open_url)
            && self.areas.is_subset(&approved.areas)
            && self.calls.is_subset(&approved.calls)
            && self.read.iter().all(|entry| approved.read.contains(entry))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Sidecar {
    pub(crate) program: String,
    pub(crate) ports: BTreeSet<u16>,
    #[serde(
        default,
        rename = "allowEnv",
        skip_serializing_if = "BTreeSet::is_empty"
    )]
    pub(crate) allow_env: BTreeSet<String>,
}

impl Sidecar {
    pub(crate) fn within(&self, approved: &Self) -> bool {
        self.program == approved.program
            && self.ports.is_subset(&approved.ports)
            && self.allow_env.is_subset(&approved.allow_env)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Download {
    pub(crate) host: String,
    #[serde(rename = "maxBytes")]
    pub(crate) max_bytes: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum ProgramSource {
    #[default]
    Path,
    Data,
}

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Program {
    #[serde(rename = "program")]
    pub(crate) name: String,
    #[serde(default, skip_serializing_if = "is_default")]
    pub(crate) from: ProgramSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) env: Option<Env>,
    #[serde(
        default,
        rename = "allowEnv",
        skip_serializing_if = "BTreeSet::is_empty"
    )]
    pub(crate) allow_env: BTreeSet<String>,
}

impl Program {
    pub(crate) fn within(&self, approved: &Self) -> bool {
        self.name == approved.name
            && self.from == approved.from
            && (self.env.is_none() || approved.env == Some(Env::Inherit))
            && self.allow_env.is_subset(&approved.allow_env)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Env {
    Inherit,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum FetchError {
    #[error("fetch host {0:?} must be http://127.0.0.1:<port> or http://localhost:<port>")]
    BareLoopback(String),
    #[error("loopback fetch needs an approved explicit HTTP port (IPv6 is unsupported)")]
    LoopbackPort,
    #[error("fetch host {0:?} must be a hostname, or http://127.0.0.1:<port>")]
    NotHostname(String),
    #[error("fetch host {0:?} needs a host")]
    NoHost(String),
    #[error("http fetch is only for 127.0.0.1 or localhost, not {0:?}")]
    HttpNotLoopback(String),
    #[error("local fetch {0:?} must be only http://host:port")]
    LocalShape(String),
    #[error("local fetch {0:?} needs an explicit port")]
    NeedsPort(String),
    #[error("local fetch {0:?} needs a valid explicit port")]
    BadPort(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_localhost_grant_is_normalised_to_127_0_0_1() {
        let fetch: Fetch = serde_json::from_value(serde_json::json!({
            "host": "http://localhost:3847",
            "methods": ["GET"]
        }))
        .unwrap();
        assert_eq!(
            fetch.kind().unwrap(),
            FetchKind::Loopback {
                host: "127.0.0.1".into(),
                port: 3847
            }
        );
        let view = fetch.view_grant().unwrap();
        assert_eq!(view.scheme, ViewScheme::Http);
        assert_eq!(view.host, "127.0.0.1");
        assert_eq!(view.port, 3847);
        assert!(fetch.allows(&url::Url::parse("http://127.0.0.1:3847/x").unwrap(), "GET"));
        assert!(!fetch.allows(&url::Url::parse("http://localhost:3847/x").unwrap(), "GET"));
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Fetch {
    pub(crate) host: String,
    pub(crate) methods: BTreeSet<Method>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FetchKind {
    Remote,
    Loopback { host: String, port: u16 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewScheme {
    Http,
    Https,
}

impl ViewScheme {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::Https => "https",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ViewGrant {
    pub scheme: ViewScheme,
    pub host: String,
    pub port: u16,
}

impl Fetch {
    pub(crate) fn kind(&self) -> Result<FetchKind, FetchError> {
        parse_fetch_host(&self.host)
    }

    pub(crate) fn view_grant(&self) -> Result<ViewGrant, FetchError> {
        match self.kind()? {
            FetchKind::Remote => Ok(ViewGrant {
                scheme: ViewScheme::Https,
                host: self.host.to_ascii_lowercase(),
                port: 443,
            }),
            FetchKind::Loopback { host, port } => Ok(ViewGrant {
                scheme: ViewScheme::Http,
                host,
                port,
            }),
        }
    }

    pub(crate) fn target(&self, url: &url::Url) -> Option<FetchKind> {
        let host = url.host_str()?;
        match self.kind().ok()? {
            FetchKind::Remote => (url.scheme() == "https"
                && host.eq_ignore_ascii_case(&self.host)
                && url.port_or_known_default() == Some(443))
            .then_some(FetchKind::Remote),
            FetchKind::Loopback {
                host: granted,
                port,
            } => (url.scheme() == "http"
                && host.eq_ignore_ascii_case(&granted)
                && url.port_or_known_default() == Some(port))
            .then_some(FetchKind::Loopback {
                host: granted,
                port,
            }),
        }
    }

    pub(crate) fn allows(&self, url: &url::Url, method: &str) -> bool {
        self.target(url).is_some()
            && self
                .methods
                .iter()
                .any(|allowed| allowed.name().eq_ignore_ascii_case(method))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(crate) enum Method {
    #[serde(rename = "GET")]
    Get,
    #[serde(rename = "POST")]
    Post,
}

impl Method {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Post => "POST",
        }
    }
}

pub(crate) fn parse_fetch_host(raw: &str) -> Result<FetchKind, FetchError> {
    if raw.eq_ignore_ascii_case("127.0.0.1") || raw.eq_ignore_ascii_case("localhost") {
        return Err(FetchError::BareLoopback(raw.to_owned()));
    }
    if reaches_this_computer(raw) {
        return Err(FetchError::LoopbackPort);
    }
    match url::Url::parse(raw) {
        Ok(url) => {
            if url.scheme() != "http" {
                return Err(FetchError::NotHostname(raw.to_owned()));
            }
            let Some(host) = url.host_str() else {
                return Err(FetchError::NoHost(raw.to_owned()));
            };
            if !host.eq_ignore_ascii_case("127.0.0.1") && !host.eq_ignore_ascii_case("localhost") {
                return Err(FetchError::HttpNotLoopback(host.to_owned()));
            }
            let port = explicit_loopback_port(raw)?;
            if url.path() != "/" && !url.path().is_empty()
                || url.query().is_some()
                || url.fragment().is_some()
                || !url.username().is_empty()
                || url.password().is_some()
            {
                return Err(FetchError::LocalShape(raw.to_owned()));
            }
            Ok(FetchKind::Loopback {
                host: "127.0.0.1".to_owned(),
                port,
            })
        }
        Err(_)
            if raw.contains("://")
                || raw.contains(':')
                || raw.is_empty()
                || raw.contains('/')
                || raw.contains(' ') =>
        {
            Err(FetchError::NotHostname(raw.to_owned()))
        }
        Err(_) => Ok(FetchKind::Remote),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LocalHost {
    IpLiteral,
    ThisComputer,
}

pub(crate) fn local_host(host: &str) -> Option<LocalHost> {
    if is_ip_literal(host) {
        return Some(LocalHost::IpLiteral);
    }
    let dns = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.')
        .to_ascii_lowercase();
    (dns == "localhost" || dns.ends_with(".localhost")).then_some(LocalHost::ThisComputer)
}

// Names that dial this computer must not become a remote HTTPS grant.
pub(crate) fn reaches_this_computer(raw: &str) -> bool {
    local_host(raw).is_some()
}

// `Url::port` drops a scheme's default, so `http://127.0.0.1:80` looks unported.
fn explicit_loopback_port(raw: &str) -> Result<u16, FetchError> {
    let Some((_, authority)) = raw.split_once("://") else {
        return Err(FetchError::NeedsPort(raw.to_owned()));
    };
    let authority = authority
        .split_once(['/', '?', '#'])
        .map_or(authority, |(head, _)| head);
    let Some((_, port)) = authority.rsplit_once(':') else {
        return Err(FetchError::NeedsPort(raw.to_owned()));
    };
    port.parse::<u16>()
        .map_err(|_| FetchError::BadPort(raw.to_owned()))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Clipboard {
    pub(crate) read: bool,
    pub(crate) write: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Area {
    Threads,
    Database,
    Process,
    Browser,
    Chat,
    Programs,
}

impl Area {
    pub(crate) fn phrase(self) -> &'static str {
        match self {
            Self::Threads => {
                "reads, starts and changes your threads, can type into threads and press Enter (which can run any command as you), reads their screen text, and reads their changed files"
            }
            Self::Database => "keeps its own database",
            Self::Process => "starts and stops the programs listed here",
            Self::Browser => "opens and drives the Browser tab for a thread it names",
            Self::Chat => {
                "reads a chat thread's transcript, sends a prompt, cancels the reply, and reads and changes its prompt box"
            }
            Self::Programs => {
                "lists your programs, saves new program lines, and asks to remove saved programs"
            }
        }
    }
}

pub(crate) const MAX_ALLOW_ENV: usize = 16;

pub(crate) fn is_forbidden_child_env(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    ["LD_", "DYLD_", "KG_", "KAGAN_", "XDG_", "GIT_"]
        .iter()
        .any(|prefix| upper.starts_with(prefix))
        || matches!(
            upper.as_str(),
            "GLIBC_TUNABLES"
                | "GCONV_PATH"
                | "LOCPATH"
                | "HOSTALIASES"
                | "RES_OPTIONS"
                | "PATH"
                | "PATHEXT"
                | "IFS"
                | "ENV"
                | "BASH_ENV"
                | "ZDOTDIR"
                | "CDPATH"
                | "SHELLOPTS"
                | "PS4"
                | "NODE_OPTIONS"
                | "NODE_PATH"
                | "PYTHONSTARTUP"
                | "PYTHONPATH"
                | "PYTHONHOME"
                | "RUBYOPT"
                | "RUBYLIB"
                | "PERL5OPT"
                | "PERL5LIB"
                | "PERL5DB"
                | "JAVA_TOOL_OPTIONS"
                | "_JAVA_OPTIONS"
                | "CLASSPATH"
                | "DOTNET_STARTUP_HOOKS"
                | "ELECTRON_RUN_AS_NODE"
                | "RUSTC_WRAPPER"
                | "CARGO_BUILD_RUSTC_WRAPPER"
                | "SSH_ASKPASS"
                | "EDITOR"
                | "VISUAL"
                | "PAGER"
                | "LESSOPEN"
                | "LESSCLOSE"
                | "HOME"
                | "USERPROFILE"
                | "APPDATA"
                | "LOCALAPPDATA"
                | "SSH_AUTH_SOCK"
                | "HTTP_PROXY"
                | "HTTPS_PROXY"
                | "ALL_PROXY"
                | "NO_PROXY"
                | "SSL_CERT_FILE"
                | "SSL_CERT_DIR"
                | "NODE_EXTRA_CA_CERTS"
        )
}

fn env_name_ok(name: &str) -> bool {
    let mut chars = name.chars();
    if !chars.next().is_some_and(|first| first.is_ascii_uppercase()) {
        return false;
    }
    name.len() <= 64
        && name
            .bytes()
            .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_')
}

pub(crate) fn is_ip_literal(host: &str) -> bool {
    let bare = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.');
    bare.parse::<std::net::IpAddr>().is_ok()
        || matches!(
            url::Host::parse(bare),
            Ok(url::Host::Ipv4(_) | url::Host::Ipv6(_))
        )
}

fn check_allow_env(kind: &str, program: &str, allow_env: &BTreeSet<String>) -> Result<(), Error> {
    if allow_env.len() > MAX_ALLOW_ENV {
        return Err(Error::Invalid(format!(
            "{kind} {program} allows at most {MAX_ALLOW_ENV} environment variables"
        )));
    }
    for name in allow_env {
        if !env_name_ok(name) || is_forbidden_child_env(name) {
            return Err(Error::Invalid(format!(
                "{kind} {program} cannot set environment variable {name:?}"
            )));
        }
    }
    Ok(())
}

pub(crate) const KG_REFUSAL: &str =
    "kg cannot be granted: a plugin reaches kagan through the host, not its command line";

pub(crate) fn is_kg(name: &str) -> bool {
    Path::new(name)
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case("kg") || name.eq_ignore_ascii_case("kg.exe"))
}

fn check_not_kg(path: &Path) -> Result<(), Error> {
    if path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(is_kg)
    {
        return Err(Error::Invalid(KG_REFUSAL.into()));
    }
    Ok(())
}

fn check_data_path(name: &str, label: &str) -> Result<(), Error> {
    if Path::new(name)
        .components()
        .any(|component| !matches!(component, Component::Normal(_)))
    {
        return Err(Error::Invalid(format!(
            "{label} must be a relative path inside the plugin's data folder"
        )));
    }
    Ok(())
}

fn check_inside_data(data_dir: &Path, name: &str, kind: &str) -> Result<(), Error> {
    let Ok(data_canon) = dunce::canonicalize(data_dir) else {
        return Ok(());
    };
    let refused = |why: String| Error::Invalid(format!("{kind} {name}: {why}"));
    let mut prefix = data_dir.join(name);
    while !prefix.exists() && !prefix.is_symlink() {
        if !prefix.pop() {
            return Err(refused("cannot read the plugin's data folder".into()));
        }
    }
    let target = dunce::canonicalize(&prefix)
        .map_err(|error| refused(format!("cannot read it: {error}")))?;
    if !target.starts_with(&data_canon) {
        return Err(refused("must stay inside the plugin's data folder".into()));
    }
    #[cfg(unix)]
    if data_dir.join(name).is_file() {
        use std::os::unix::fs::PermissionsExt as _;
        let executable = target
            .metadata()
            .is_ok_and(|metadata| metadata.permissions().mode() & 0o111 != 0);
        if !executable {
            return Err(refused("is not executable".into()));
        }
    }
    Ok(())
}

fn valid_program_name(name: &str) -> bool {
    !name.is_empty() && !name.contains('\0') && !name.contains('\\')
}

pub(crate) fn check_program(program: &Program, data_dir: &Path) -> Result<(), Error> {
    check_allow_env("run", &program.name, &program.allow_env)?;
    if !valid_program_name(&program.name) {
        return Err(Error::Invalid(
            "run program must be a name on PATH, or with from data a relative path in the plugin's data folder".into(),
        ));
    }
    let path = Path::new(&program.name);
    match program.from {
        ProgramSource::Path => {
            if path.components().count() != 1 {
                return Err(Error::Invalid("run program must be a name on PATH".into()));
            }
        }
        ProgramSource::Data => {
            check_data_path(&program.name, "run program with from data")?;
        }
    }
    check_not_kg(path)?;
    if matches!(program.from, ProgramSource::Data) {
        check_inside_data(data_dir, &program.name, "run")?;
    }
    Ok(())
}

pub(crate) fn check_sidecar_program(sidecar: &Sidecar, data_dir: &Path) -> Result<(), Error> {
    check_allow_env("sidecar", &sidecar.program, &sidecar.allow_env)?;
    if !valid_program_name(&sidecar.program) {
        return Err(Error::Invalid(
            "sidecar program must be a relative path inside the plugin's data folder".into(),
        ));
    }
    check_data_path(&sidecar.program, "sidecar program")?;
    check_not_kg(Path::new(&sidecar.program))?;
    check_inside_data(data_dir, &sidecar.program, "sidecar")
}
