use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use crate::semver::Version;
use kg_domain::{OpError, ThreadId};

use super::command::{resolve_acp_in, saved_as_acp};
use crate::host::database::Result;
use crate::host::program::{ProgramEnvironment, locate, search_path, version_of};
use crate::thread::agent;
use crate::thread::conversation::Start;
use crate::thread::terminal::utf8_locale;
use crate::workspace::WorkspaceHandle;

use super::start::{Launch, Opening, Session};
use super::wire::{EnvVariable, McpServerStdio};

const CLAUDE_CODE_EXECUTABLE: &str = "CLAUDE_CODE_EXECUTABLE";
const MIN_CLAUDE_CLI_VERSION: &str = "2.1.327";

pub(super) async fn launch(
    handle: &WorkspaceHandle,
    record: &kg_domain::Thread,
    folder: &Path,
    start: Start,
    opening: Opening,
    pinned: Vec<String>,
) -> Result<Launch> {
    let environment = handle.program_environment();
    let home = handle.program_home();
    let database = handle.database()?;
    let direct_acp = saved_as_acp(&database, &record.provider).await?;
    let mut program = resolve_acp_in(
        &record.provider,
        direct_acp,
        environment.as_ref(),
        home.as_deref(),
    )
    .map_err(|error| OpError::Invalid(error.to_string()))?;
    mount_worktree_git_dir(&record.provider, folder, &mut program.args);
    if !program.unmapped.is_empty() {
        let text = format!(
            "Some saved program flags are not forwarded in Chat (ACP) mode: {}",
            program.unmapped.join(" ")
        );
        let _ = handle
            .events(
                record.id.clone(),
                vec![kg_domain::EventKind::Notice {
                    severity: kg_domain::NoticeSeverity::Warning,
                    text,
                }],
            )
            .await;
    }
    let integration = agent::integrate(handle, record, folder, start).await?;
    let (cli, socket) =
        handle.update(|workspace, _| (workspace.cli.clone(), workspace.socket.clone()))?;
    let mut env = integration.env;
    if let Some(locale) = handle.runtime()?.spawn_blocking(utf8_locale).await {
        env.push(("LANG".into(), locale.into()));
    }
    if let Some(path) =
        resolve_claude_cli(handle, &record.provider, &env, environment, home).await?
    {
        env.push((CLAUDE_CODE_EXECUTABLE.into(), path));
    }
    let args = program.args;
    let servers = mcp_servers(&record.id, &cli, socket.as_deref());
    Ok(Launch {
        program: program.path,
        args,
        cwd: folder.to_owned(),
        env,
        session: Session {
            opening,
            servers,
            note: integration.note,
            plugin: integration.plugin,
            allow_native_subagents: integration.allow_native_subagents,
            forwarded: program.forwarded,
            pinned,
        },
        cli,
    })
}

fn mcp_servers(id: &ThreadId, cli: &Path, socket: Option<&OsStr>) -> Vec<McpServerStdio> {
    let mut server = McpServerStdio::new("kagan", cli).args(vec![
        "mcp".to_owned(),
        "--thread".to_owned(),
        id.0.clone(),
    ]);
    if let Some(socket) = socket {
        server = server.env(vec![EnvVariable::new(
            "KG_SOCKET",
            socket.to_string_lossy(),
        )]);
    }
    vec![server]
}

fn mount_worktree_git_dir(line: &str, folder: &Path, args: &mut Vec<OsString>) {
    if kg_domain::chat_command(line).is_none_or(|command| command.program != "agy") {
        return;
    }
    let Some(common) = worktree_common_dir(folder) else {
        return;
    };
    if has_add_dir(args, folder, &common) {
        return;
    }
    args.push(OsString::from("--add-dir"));
    args.push(common.into_os_string());
}

fn worktree_common_dir(folder: &Path) -> Option<PathBuf> {
    let common = linked_git_common_dir(folder)?;
    let folder = dunce::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf());
    if !common.is_dir() || common.starts_with(&folder) {
        return None;
    }
    if !back_reference(&common, &folder) {
        return None;
    }
    Some(common)
}

fn linked_git_common_dir(folder: &Path) -> Option<PathBuf> {
    let dotgit = folder.join(".git");
    if dotgit.is_dir() {
        return None;
    }
    if !std::fs::symlink_metadata(&dotgit).is_ok_and(|meta| meta.file_type().is_file()) {
        return None;
    }
    let text = std::fs::read_to_string(&dotgit).ok()?;
    let gitdir = text
        .lines()
        .find_map(|line| line.strip_prefix("gitdir:").map(str::trim))?;
    if gitdir.is_empty() {
        return None;
    }
    let path = Path::new(gitdir);
    let dir = if path.is_absolute() {
        path.to_path_buf()
    } else {
        folder.join(path)
    };
    if !dir.join("HEAD").is_file() {
        return None;
    }
    let common = std::fs::read_to_string(dir.join("commondir"))
        .ok()
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
        .map(|text| {
            let path = Path::new(&text);
            if path.is_absolute() {
                path.to_path_buf()
            } else {
                dir.join(path)
            }
        })
        .unwrap_or(dir);
    let common = dunce::canonicalize(&common).ok()?;
    if !common.join("HEAD").is_file() {
        return None;
    }
    if !common.join("objects").is_dir() {
        return None;
    }
    if !common.join("refs").is_dir() {
        return None;
    }
    Some(common)
}

fn back_reference(common: &Path, folder: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(common.join("worktrees")) else {
        return false;
    };
    let pointed = dunce::canonicalize(folder.join(".git")).ok();
    entries.flatten().any(|entry| {
        let Ok(text) = std::fs::read_to_string(entry.path().join("gitdir")) else {
            return false;
        };
        let back = Path::new(text.trim());
        let back = if back.is_absolute() {
            back.to_path_buf()
        } else {
            entry.path().join(back)
        };
        let back = dunce::canonicalize(back).ok();
        back.is_some() && back == pointed
    })
}

fn has_add_dir(args: &[OsString], folder: &Path, dir: &Path) -> bool {
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if arg == "--add-dir" {
            if args
                .next()
                .is_some_and(|value| same_dir(folder, value, dir))
            {
                return true;
            }
        } else if let Some(value) = arg
            .to_str()
            .and_then(|text| text.strip_prefix("--add-dir="))
            && same_dir(folder, OsStr::new(value), dir)
        {
            return true;
        }
    }
    false
}

fn same_dir(folder: &Path, value: &OsStr, dir: &Path) -> bool {
    let candidate = Path::new(value);
    let candidate = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        folder.join(candidate)
    };
    dunce::canonicalize(&candidate)
        .unwrap_or(candidate)
        .as_path()
        == dir
}

#[cfg(test)]
#[path = "launch_test.rs"]
mod tests;

async fn resolve_claude_cli(
    handle: &WorkspaceHandle,
    provider: &str,
    env: &[(OsString, OsString)],
    environment: Option<ProgramEnvironment>,
    home: Option<PathBuf>,
) -> Result<Option<OsString>> {
    let Ok((name, _)) = kg_domain::split_program(provider) else {
        return Ok(None);
    };
    if Path::new(&name).file_stem().and_then(OsStr::to_str) != Some("claude") {
        return Ok(None);
    }
    let process_override = std::env::var_os(CLAUDE_CODE_EXECUTABLE);
    if has_claude_override(env, process_override.as_deref()) {
        return Ok(None);
    }
    let provider = provider.to_owned();
    Ok(handle
        .runtime()?
        .spawn_blocking(move || {
            claude_cli_executable(&provider, &[], None, environment.as_ref(), home.as_deref())
        })
        .await)
}

fn has_claude_override(env: &[(OsString, OsString)], process_override: Option<&OsStr>) -> bool {
    process_override.is_some_and(|value| !value.is_empty())
        || env.iter().any(|(key, value)| {
            key.to_str()
                .is_some_and(|name| name.eq_ignore_ascii_case(CLAUDE_CODE_EXECUTABLE))
                && !value.is_empty()
        })
}

fn claude_cli_executable(
    line: &str,
    env: &[(OsString, OsString)],
    process_override: Option<&OsStr>,
    environment: Option<&ProgramEnvironment>,
    home: Option<&Path>,
) -> Option<OsString> {
    if has_claude_override(env, process_override) {
        return None;
    }
    let (name, _) = kg_domain::split_program(line).ok()?;
    if Path::new(&name).file_stem().and_then(OsStr::to_str) != Some("claude") {
        return None;
    }
    let path = locate(
        Path::new(&name),
        search_path(environment).as_deref(),
        kg_process::pathext().as_deref(),
        home,
    )?;
    if is_unsupported_batch(&path) {
        return None;
    }
    let local = version_of(&path)
        .as_deref()
        .and_then(parse_leading_version)?;
    let minimum = Version::parse(MIN_CLAUDE_CLI_VERSION).ok()?;
    (local >= minimum).then(|| path.into_os_string())
}

fn is_unsupported_batch(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(OsStr::to_str) else {
        return false;
    };
    if !ext.eq_ignore_ascii_case("bat") && !ext.eq_ignore_ascii_case("cmd") {
        return false;
    }
    !path
        .file_name()
        .and_then(OsStr::to_str)
        .is_some_and(|name| name.eq_ignore_ascii_case("claude.cmd"))
}

fn parse_leading_version(output: &str) -> Option<Version> {
    let token = output.split_whitespace().next()?;
    Version::parse(token.trim_start_matches('v')).ok()
}
