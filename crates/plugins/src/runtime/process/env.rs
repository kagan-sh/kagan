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
    if cfg!(windows) {
        key.to_string_lossy().to_ascii_uppercase()
    } else {
        key.to_string_lossy().into_owned()
    }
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
    const PREFIXES: [&str; 33] = [
        "ANTHROPIC_",
        "OPENAI_",
        "AWS_",
        "GEMINI_",
        "GOOGLE_",
        "VERTEX_",
        "AZURE_",
        "CLAUDE_",
        "OPENROUTER_",
        "MISTRAL_",
        "DEEPSEEK_",
        "GROQ_",
        "COHERE_",
        "HUGGINGFACE_",
        "HF_",
        "NPM_",
        "PYPI_",
        "TWINE_",
        "CARGO_",
        "DOCKER_",
        "GITHUB_",
        "GH_",
        "GITLAB_",
        "BITBUCKET_",
        "LINEAR_",
        "NOTION_",
        "STRIPE_",
        "SLACK_",
        "DISCORD_",
        "TWILIO_",
        "SENDGRID_",
        "SENTRY_",
        "GIT_CONFIG_",
    ];
    const SUFFIXES: [&str; 10] = [
        "_TOKEN",
        "_SECRET",
        "_SECRET_KEY",
        "_API_KEY",
        "_ACCESS_KEY",
        "_PRIVATE_KEY",
        "_PASSWORD",
        "_CREDENTIALS",
        "_PROXY",
        "_KEY",
    ];
    let key = key.to_string_lossy().to_ascii_uppercase();
    key == "SSH_AUTH_SOCK"
        || key == "KUBECONFIG"
        || key == "PGPASSWORD"
        || key == "DATABASE_URL"
        || key == "GIT_ASKPASS"
        || key == "GIT_CONFIG"
        || key == "TOKEN"
        || key == "SECRET"
        || key == "PASSWORD"
        || PREFIXES.iter().any(|prefix| key.starts_with(prefix))
        || SUFFIXES.iter().any(|suffix| key.ends_with(suffix))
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
#[path = "env_test.rs"]
mod tests;
