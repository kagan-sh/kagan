#![expect(
    clippy::disallowed_types,
    reason = "temporary W0-B allowlist: std::process::Command call sites are cleaned up in W1 and W2"
)]
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Command;

use kg_process::{find_program, pathext};

use crate::manifest::is_forbidden_child_env;
use crate::module::HostError;
use crate::runtime::error_kind::HostErrorKind;

const MAX_ENV_VALUE: usize = 4096;

fn env_key(key: &OsStr) -> String {
    let mut key = key.to_string_lossy().into_owned();
    if cfg!(windows) {
        key.make_ascii_uppercase();
    }
    key
}

fn env_allowed(key: &OsStr) -> bool {
    let key = env_key(key);
    matches!(
        key.as_str(),
        "HOME" | "USERPROFILE" | "APPDATA" | "LOCALAPPDATA" | "LANG" | "TERM" | "PATH"
    ) || key.starts_with("XDG_")
}

fn is_kagan_env(key: &OsStr) -> bool {
    let upper = key.to_string_lossy().to_ascii_uppercase();
    upper.starts_with("KG_") || upper.starts_with("KAGAN_")
}

fn leaks_token(key: &OsStr) -> bool {
    let key = env_key(key);
    key == "SSH_AUTH_SOCK" || key.starts_with("GH_")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ProgramOrigin {
    HostSearch,
    DataDir,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EnvMode {
    Isolated,
    Inherit,
}

fn filtered_env(
    vars: impl Iterator<Item = (OsString, OsString)>,
    env: EnvMode,
    origin: ProgramOrigin,
) -> Vec<(OsString, OsString)> {
    let inherit = matches!(env, EnvMode::Inherit);
    let from_data = matches!(origin, ProgramOrigin::DataDir);
    vars.filter(|(key, _)| {
        !is_kagan_env(key) && (inherit || env_allowed(key)) && (!from_data || !leaks_token(key))
    })
    .collect()
}

pub(crate) fn command(
    program: &Path,
    origin: ProgramOrigin,
    args: &[String],
    cwd: &Path,
    env_mode: EnvMode,
    extra: Vec<(OsString, OsString)>,
) -> Result<Command, HostError> {
    let path = kg_process::user_path().and_then(|path| absolute_only(&path));
    let mut env = with_path(
        filtered_env(std::env::vars_os(), env_mode, origin),
        path.as_deref(),
    );
    env.extend(extra);
    let program = if matches!(origin, ProgramOrigin::DataDir) {
        program.to_owned()
    } else {
        find_program(program, path.as_deref(), pathext().as_deref())
            .ok_or_else(|| HostError::new(format!("program {} not found", program.display())))?
    };
    let mut command = Command::new(program);
    command.args(args).env_clear().envs(env).current_dir(cwd);
    Ok(command)
}

// Keeps only the absolute folders of `path`. A relative one would search inside the run's folder, which may be a cloned repo.
fn absolute_only(path: &OsStr) -> Option<OsString> {
    let dirs: Vec<PathBuf> = std::env::split_paths(path)
        .filter(|dir| dir.is_absolute())
        .collect();
    std::env::join_paths(dirs).ok()
}

// Sets `PATH` to the login shell's, so the program and the helpers it starts are found as they are in a terminal.
fn with_path(
    mut env: Vec<(OsString, OsString)>,
    path: Option<&OsStr>,
) -> Vec<(OsString, OsString)> {
    let Some(path) = path else {
        return env;
    };
    env.retain(|(key, _)| env_key(key) != "PATH");
    env.push((OsString::from("PATH"), path.to_owned()));
    env
}

pub(crate) fn env_options(
    allow_env: &BTreeSet<String>,
    env: Option<&BTreeMap<String, String>>,
    kind: &str,
) -> Result<Vec<(OsString, OsString)>, HostError> {
    let mut extra = Vec::new();
    if let Some(env) = env {
        for (key, value) in env {
            if !allow_env.contains(key) {
                return Err(HostErrorKind::NotGranted.error(format!(
                    "environment variable {key} is not granted for {kind}"
                )));
            }
            if is_forbidden_child_env(key) {
                return Err(HostErrorKind::Invalid.error(format!(
                    "environment variable {key} cannot be set for {kind}"
                )));
            }
            if value.contains('\0') {
                return Err(HostErrorKind::Invalid
                    .error(format!("environment variable {key} cannot hold a NUL byte")));
            }
            if value.len() > MAX_ENV_VALUE {
                return Err(HostErrorKind::Invalid.error(format!(
                    "environment variable {key} is longer than {MAX_ENV_VALUE} bytes"
                )));
            }
            extra.push((OsString::from(key.as_str()), OsString::from(value.as_str())));
        }
    }
    Ok(extra)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plugin_program_gets_no_host_socket_or_data_folder() {
        for name in ["KG_DATA_DIR", "KG_SOCKET", "KAGAN_STATE", "kg_thread_id"] {
            assert!(!env_allowed(std::ffi::OsStr::new(name)), "{name}");
            assert!(is_kagan_env(std::ffi::OsStr::new(name)), "{name}");
        }
        let vars = [
            (OsString::from("KG_DATA_DIR"), OsString::from("/data")),
            (OsString::from("KAGAN_STATE"), OsString::from("state")),
            (OsString::from("HOME"), OsString::from("/home")),
        ];
        assert_eq!(
            filtered_env(
                vars.iter().cloned(),
                EnvMode::Isolated,
                ProgramOrigin::HostSearch
            ),
            [(OsString::from("HOME"), OsString::from("/home"))],
            "the allowlist keeps HOME and drops the host's own names"
        );
        assert_eq!(
            filtered_env(
                vars.iter().cloned(),
                EnvMode::Inherit,
                ProgramOrigin::HostSearch
            ),
            [(OsString::from("HOME"), OsString::from("/home"))],
            "env inherit still drops the host's own names"
        );
    }

    #[test]
    fn only_absolute_folders_go_on_the_path() {
        let absolute = std::env::temp_dir();
        let tools = absolute.join("tools");
        let input = std::env::join_paths([
            absolute.as_path(),
            Path::new(""),
            Path::new("node_modules/.bin"),
            Path::new("bin"),
            tools.as_path(),
        ])
        .unwrap();
        let kept = absolute_only(&input).unwrap();
        let dirs: Vec<PathBuf> = std::env::split_paths(&kept).collect();
        assert_eq!(dirs, [absolute, tools]);
    }

    #[test]
    fn the_login_path_replaces_the_app_path_and_keeps_the_rest() {
        let env = vec![
            (OsString::from("HOME"), OsString::from("home")),
            (OsString::from("PATH"), OsString::from("/usr/bin:/bin")),
        ];
        let replaced = with_path(env.clone(), Some(OsStr::new("/opt/homebrew/bin:/usr/bin")));
        let paths: Vec<_> = replaced
            .iter()
            .filter(|(key, _)| env_key(key) == "PATH")
            .map(|(_, value)| value.to_string_lossy().into_owned())
            .collect();
        assert_eq!(paths, ["/opt/homebrew/bin:/usr/bin"]);
        assert!(
            replaced
                .iter()
                .any(|(key, value)| key == "HOME" && value == "home")
        );
        assert_eq!(with_path(env.clone(), None), env);
    }

    #[test]
    fn allowlist_keeps_env_key_case_exact_except_on_windows() {
        for name in ["SSH_AUTH_SOCK", "GH_TOKEN", "GH_ENTERPRISE_TOKEN"] {
            assert!(!env_allowed(std::ffi::OsStr::new(name)), "{name}");
            assert!(leaks_token(std::ffi::OsStr::new(name)), "{name}");
        }
        let vars = [
            ("HOME", "home"),
            ("Home", "folded"),
            ("PATH", "path"),
            ("Path", "folded-path"),
            ("XDG_RUNTIME_DIR", "xdg"),
            ("xdg_runtime_dir", "folded-xdg"),
            ("KG_DATA_DIR", "data"),
            ("kg_data_dir", "folded-data"),
            ("KG_SOCKET", "socket"),
            ("kg_socket", "folded-socket"),
            ("GH_TOKEN", "gh"),
            ("gh_token", "folded-gh"),
            ("SSH_AUTH_SOCK", "sock"),
            ("SECRET", "no"),
        ]
        .into_iter()
        .map(|(key, value)| {
            (
                std::ffi::OsString::from(key),
                std::ffi::OsString::from(value),
            )
        });
        let kept: Vec<_> = filtered_env(vars, EnvMode::Isolated, ProgramOrigin::HostSearch)
            .into_iter()
            .map(|(key, value)| {
                (
                    key.to_string_lossy().into_owned(),
                    value.to_string_lossy().into_owned(),
                )
            })
            .collect();
        #[cfg(windows)]
        let expected = [
            ("HOME", "home"),
            ("Home", "folded"),
            ("PATH", "path"),
            ("Path", "folded-path"),
            ("XDG_RUNTIME_DIR", "xdg"),
            ("xdg_runtime_dir", "folded-xdg"),
        ];
        #[cfg(not(windows))]
        let expected = [
            ("HOME", "home"),
            ("PATH", "path"),
            ("XDG_RUNTIME_DIR", "xdg"),
        ];
        assert_eq!(
            kept,
            expected.map(|(key, value)| (key.to_owned(), value.to_owned()))
        );
        // The app's own data folder and socket left the allowlist: a grant names powers,
        // not the host's private files.
        for (key, _) in &kept {
            assert!(
                !key.to_ascii_uppercase().starts_with("KG_"),
                "the allowlist kept {key}"
            );
        }
    }

    #[test]
    fn a_data_binary_never_sees_host_tokens() {
        let vars = [
            (OsString::from("GH_TOKEN"), OsString::from("secret")),
            (OsString::from("SSH_AUTH_SOCK"), OsString::from("/sock")),
            (OsString::from("KG_SOCKET"), OsString::from("/sock")),
            (OsString::from("HOME"), OsString::from("/home")),
        ];
        let host = filtered_env(
            vars.iter().cloned(),
            EnvMode::Inherit,
            ProgramOrigin::HostSearch,
        );
        for token in ["GH_TOKEN", "SSH_AUTH_SOCK"] {
            assert!(
                host.iter().any(|(key, _)| key == OsStr::new(token)),
                "a host program keeps {token}: {host:?}"
            );
        }
        assert_eq!(
            filtered_env(
                vars.iter().cloned(),
                EnvMode::Inherit,
                ProgramOrigin::DataDir
            ),
            [(OsString::from("HOME"), OsString::from("/home"))],
            "a data binary drops tokens and host names"
        );
    }
}
