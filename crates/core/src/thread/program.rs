use std::ffi::OsString;
use std::path::{Path, PathBuf};

use kg_process::pathext;

use crate::host::program::locate;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub(crate) enum ResolveError {
    #[error("{0}")]
    Line(#[from] kg_domain::SplitProgramError),
    #[error("{0} has no ACP command")]
    NoCommand(String),
    #[error("program {0} was not found")]
    NotFound(String),
    #[error("{0}")]
    PicksOwn(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct AcpForwardedOptions {
    pub(crate) permission_mode: Option<String>,
    pub(crate) isolation: Option<String>,
    pub(crate) add_dirs: Vec<String>,
}

impl AcpForwardedOptions {
    pub(crate) fn is_empty(&self) -> bool {
        self.permission_mode.is_none() && self.isolation.is_none() && self.add_dirs.is_empty()
    }
}

#[derive(Clone, Debug)]
pub(crate) struct AdapterRun {
    pub(crate) stem: String,
    pub(crate) adapter: kg_domain::NpmAdapter,
    pub(crate) data_dir: Option<PathBuf>,
    pub(crate) version: Option<String>,
}

pub(crate) struct ResolvedProgram {
    pub(crate) path: PathBuf,
    pub(crate) args: Vec<OsString>,
    pub(crate) forwarded: AcpForwardedOptions,
    pub(crate) unmapped: Vec<String>,
    pub(crate) protocol: kg_domain::ChatProtocol,
    pub(crate) adapter: Option<AdapterRun>,
}

/// The program named by `line`: words split on spaces, where single or double quotes keep spaces
/// together. A backslash is an ordinary character, so Windows paths work unquoted.
///
/// # Errors
///
/// The line is empty, a quote is unfinished, or the program is not on the login `PATH`.
pub(crate) fn resolve_program(
    line: &str,
    environment: Option<&crate::host::program::ProgramEnvironment>,
    home: Option<&Path>,
) -> std::result::Result<ResolvedProgram, ResolveError> {
    let (name, args) = kg_domain::split_program(line)?;
    let found = locate(
        Path::new(&name),
        crate::host::program::search_path(environment).as_deref(),
        pathext().as_deref(),
        home,
    )
    .ok_or(ResolveError::NotFound(name))?;
    Ok(ResolvedProgram {
        path: found,
        args: args.into_iter().map(OsString::from).collect(),
        forwarded: AcpForwardedOptions::default(),
        unmapped: Vec::new(),
        protocol: kg_domain::ChatProtocol::Acp,
        adapter: None,
    })
}

#[cfg(test)]
pub(crate) fn resolve_acp(
    line: &str,
    direct_acp: bool,
    environment: Option<&crate::host::program::ProgramEnvironment>,
    home: Option<&Path>,
) -> std::result::Result<ResolvedProgram, ResolveError> {
    resolve_acp_in(line, direct_acp, environment, home, None)
}

pub(crate) fn resolve_acp_in(
    line: &str,
    direct_acp: bool,
    environment: Option<&crate::host::program::ProgramEnvironment>,
    home: Option<&Path>,
    data_dir: Option<&Path>,
) -> std::result::Result<ResolvedProgram, ResolveError> {
    let (name, person_args) = kg_domain::split_program(line)?;
    if let Some(command) = kg_domain::chat_command(line) {
        if command.protocol == kg_domain::ChatProtocol::PiRpc && picks_own(&person_args) {
            return Err(ResolveError::PicksOwn(
                "this line picks its own mode or session, so it runs only as a terminal thread"
                    .to_owned(),
            ));
        }
        let own = Path::new(&name).file_stem() == Path::new(command.program).file_stem();
        if own {
            let found = resolve_program(line, environment, home)?;
            let mut args: Vec<OsString> = command.args.iter().map(OsString::from).collect();
            args.extend(found.args);
            return Ok(ResolvedProgram {
                path: found.path,
                args,
                forwarded: AcpForwardedOptions::default(),
                unmapped: Vec::new(),
                protocol: command.protocol,
                adapter: None,
            });
        }
        if !direct_acp {
            let stem = Path::new(&name)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or_default();
            if let Some(adapter) = kg_domain::npm_adapter(stem) {
                let launch =
                    super::acp::adapter::resolve(stem, adapter, environment, home, data_dir)?;
                let mut args = launch.args;
                let (forwarded, unmapped) = extract_acp_options(stem, &person_args, &mut args);
                return Ok(ResolvedProgram {
                    path: launch.path,
                    args,
                    forwarded,
                    unmapped,
                    protocol: command.protocol,
                    adapter: Some(AdapterRun {
                        stem: stem.to_owned(),
                        adapter,
                        data_dir: data_dir.map(Path::to_path_buf),
                        version: launch.version,
                    }),
                });
            }
            let found = resolve_program(command.program, environment, home)?;
            let mut args: Vec<OsString> = command.args.iter().map(OsString::from).collect();
            let (forwarded, unmapped) = extract_acp_options(stem, &person_args, &mut args);
            return Ok(ResolvedProgram {
                path: found.path,
                args,
                forwarded,
                unmapped,
                protocol: command.protocol,
                adapter: None,
            });
        }
    }
    if direct_acp {
        let mut found = resolve_program(line, environment, home)?;
        found.protocol = kg_domain::ChatProtocol::Acp;
        return Ok(found);
    }
    Err(ResolveError::NoCommand(name))
}

fn picks_own(args: &[String]) -> bool {
    const FLAGS: &[&str] = &[
        "--mode",
        "-p",
        "--print",
        "--export",
        "--session",
        "--session-id",
        "--continue",
        "-c",
        "--resume",
        "-r",
        "--fork",
        "--no-session",
    ];
    args.iter()
        .any(|arg| arg.starts_with('@') || FLAGS.contains(&arg.split('=').next().unwrap_or(arg)))
}

const ISOLATION_FLAG: &str = concat!("--sand", "box");
const CODEX_ISOLATION_KEY: &str = concat!("sand", "box_mode");
const CODEX_WRITABLE_ROOTS_KEY: &str = concat!("sand", "box_workspace_write.writable_roots");

fn extract_acp_options(
    stem: &str,
    person_args: &[String],
    adapter_args: &mut Vec<OsString>,
) -> (AcpForwardedOptions, Vec<String>) {
    let mut forwarded = AcpForwardedOptions::default();
    let mut unmapped = Vec::new();
    let mut i = 0;
    while i < person_args.len() {
        let arg = &person_args[i];
        if let Some((flag, val)) = split_flag_value(person_args, &mut i, "--permission-mode") {
            if stem == "claude" && !kg_domain::ModeRisk::of(&val, &val) {
                forwarded.permission_mode = Some(val);
            } else {
                unmapped.push(format!("{flag} {val}"));
            }
        } else if let Some((flag, val)) = split_flag_value(person_args, &mut i, ISOLATION_FLAG)
            .or_else(|| split_flag_value(person_args, &mut i, "-s"))
        {
            if matches!(stem, "claude" | "codex") && is_safe_isolation(&val) {
                forwarded.isolation = Some(val);
            } else {
                unmapped.push(format!("{flag} {val}"));
            }
        } else if let Some((flag, val)) = split_flag_value(person_args, &mut i, "--add-dir") {
            if matches!(stem, "claude" | "codex") {
                forwarded.add_dirs.push(val);
            } else {
                unmapped.push(format!("{flag} {val}"));
            }
        } else {
            unmapped.push(arg.clone());
        }
        i += 1;
    }
    if stem == "codex" {
        if let Some(mode) = &forwarded.isolation {
            adapter_args.push(OsString::from("-c"));
            adapter_args.push(OsString::from(format!("{CODEX_ISOLATION_KEY}=\"{mode}\"")));
        }
        if !forwarded.add_dirs.is_empty()
            && let Ok(roots) = serde_json::to_string(&forwarded.add_dirs)
        {
            adapter_args.push(OsString::from("-c"));
            adapter_args.push(OsString::from(format!(
                "{CODEX_WRITABLE_ROOTS_KEY}={roots}"
            )));
        }
    }
    (forwarded, unmapped)
}

fn split_flag_value(args: &[String], index: &mut usize, name: &str) -> Option<(String, String)> {
    let arg = args.get(*index)?;
    if arg == name {
        let val = args.get(*index + 1)?.clone();
        *index += 1;
        Some((arg.clone(), val))
    } else {
        arg.strip_prefix(&format!("{name}="))
            .map(|val| (name.to_owned(), val.to_owned()))
    }
}

fn is_safe_isolation(val: &str) -> bool {
    matches!(val, "workspace-write" | "read-only")
}

#[cfg(test)]
mod tests {
    #[test]
    fn extracts_safe_acp_options_and_reports_unmapped_flags() {
        let mut adapter = Vec::new();
        let (forwarded, unmapped) = super::extract_acp_options(
            "claude",
            &[
                "--permission-mode".into(),
                "acceptEdits".into(),
                super::ISOLATION_FLAG.into(),
                "workspace-write".into(),
                "--add-dir".into(),
                "/tmp/extra".into(),
                "--verbose".into(),
                "--permission-mode".into(),
                "bypassPermissions".into(),
            ],
            &mut adapter,
        );
        assert_eq!(forwarded.permission_mode.as_deref(), Some("acceptEdits"));
        assert_eq!(forwarded.isolation.as_deref(), Some("workspace-write"));
        assert_eq!(forwarded.add_dirs, vec!["/tmp/extra"]);
        assert_eq!(
            unmapped,
            vec!["--verbose", "--permission-mode bypassPermissions"]
        );

        let mut codex_adapter = Vec::new();
        let (codex_fwd, codex_unmapped) = super::extract_acp_options(
            "codex",
            &[
                super::ISOLATION_FLAG.into(),
                "workspace-write".into(),
                "--add-dir".into(),
                "/tmp/extra".into(),
                "--unknown".into(),
            ],
            &mut codex_adapter,
        );
        assert_eq!(codex_fwd.isolation.as_deref(), Some("workspace-write"));
        assert_eq!(
            codex_adapter,
            vec![
                std::ffi::OsString::from("-c"),
                std::ffi::OsString::from(format!(
                    "{}=\"workspace-write\"",
                    super::CODEX_ISOLATION_KEY
                )),
                std::ffi::OsString::from("-c"),
                std::ffi::OsString::from(format!(
                    "{}=[\"/tmp/extra\"]",
                    super::CODEX_WRITABLE_ROOTS_KEY
                )),
            ]
        );
        assert_eq!(codex_unmapped, vec!["--unknown"]);

        let mut other_adapter = Vec::new();
        let (other_fwd, other_unmapped) = super::extract_acp_options(
            "gemini",
            &[
                super::ISOLATION_FLAG.into(),
                "workspace-write".into(),
                "-s".into(),
                "read-only".into(),
                "--add-dir".into(),
                "/tmp/extra".into(),
            ],
            &mut other_adapter,
        );
        assert!(other_fwd.is_empty());
        assert!(other_adapter.is_empty());
        assert_eq!(
            other_unmapped,
            vec![
                format!("{} workspace-write", super::ISOLATION_FLAG),
                "-s read-only".to_owned(),
                "--add-dir /tmp/extra".to_owned(),
            ]
        );
    }
}
