use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use gpui::{AsyncApp, WeakEntity};
use kg_domain::semver::Version;
use kg_domain::{ChatProtocol, OpError, ThreadId};

use super::command::resolve_acp_in;
use crate::Workspace;
use crate::common::closed;
use crate::host::database::Result;
use crate::host::program::{ProgramEnvironment, locate, search_path, version_of};
use crate::thread::agent;
use crate::thread::conversation::Start;
use crate::thread::program::AdapterRun;
use crate::thread::terminal::utf8_locale;
use crate::workspace::runtime;

use super::start::{Launch, Opening, Session};
use super::wire::{EnvVariable, McpServerStdio};

const CLAUDE_CODE_EXECUTABLE: &str = "CLAUDE_CODE_EXECUTABLE";
const MIN_CLAUDE_CLI_VERSION: &str = "2.1.327";

pub(super) async fn launch(
    this: &WeakEntity<Workspace>,
    record: &kg_domain::Thread,
    folder: &Path,
    start: Start,
    opening: Opening,
    cx: &mut AsyncApp,
) -> Result<Launch> {
    let environment = crate::workspace::program_environment_of(this, cx);
    let home = crate::workspace::program_home_of(this, cx);
    let provider = record.provider.trim().to_owned();
    let direct_acp = crate::workspace::database(this, cx)?
        .call(move |store| {
            Ok(store
                .saved_programs()?
                .into_iter()
                .any(|saved| saved.acp && saved.line.trim() == provider))
        })
        .await?;
    let data_dir = this
        .update(cx, |workspace, _| workspace.data_dir.clone())
        .map_err(closed)?;
    let mut program = resolve_acp_in(
        &record.provider,
        direct_acp,
        environment.as_ref(),
        home.as_deref(),
        Some(&data_dir),
    )
    .map_err(|error| OpError::Invalid(error.to_string()))?;
    if let Some(adapter) = &program.adapter {
        super::adapter::schedule(adapter, environment.as_ref(), &runtime(this, cx)?);
    }
    let protocol = program.protocol;
    mount_worktree_git_dir(&record.provider, folder, &mut program.args);
    if !program.unmapped.is_empty() {
        let text = format!(
            "Some saved program flags are not forwarded in Chat (ACP) mode: {}",
            program.unmapped.join(" ")
        );
        let _ = Workspace::events(
            this,
            record.id.clone(),
            vec![kg_domain::EventKind::Notice {
                severity: kg_domain::NoticeSeverity::Warning,
                text,
            }],
            cx,
        )
        .await;
    }
    let integration = agent::integrate(this, record, folder, start, cx).await?;
    let (cli, socket) = this
        .update(cx, |workspace, _| {
            (workspace.cli.clone(), workspace.socket.clone())
        })
        .map_err(closed)?;
    let mut env = integration.env;
    if let Some(locale) = runtime(this, cx)?.spawn_blocking(utf8_locale).await {
        env.push(("LANG".into(), locale.into()));
    }
    if let Some(path) = resolve_claude_cli(
        this,
        &record.provider,
        program.adapter.as_ref(),
        &env,
        environment,
        home,
        cx,
    )
    .await?
    {
        env.push((CLAUDE_CODE_EXECUTABLE.into(), path));
    }
    let mut args = program.args;
    if protocol == ChatProtocol::PiRpc {
        args.extend(integration.args);
        if let Opening::Load(conversation) = &opening {
            args.push(OsString::from("--session-id"));
            args.push(OsString::from(conversation.as_str()));
        }
    }
    let servers = if protocol == ChatProtocol::PiRpc {
        Vec::new()
    } else {
        mcp_servers(&record.id, &cli, socket.as_deref())
    };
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
        },
        protocol,
        adapter: program.adapter,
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
    let common = crate::thread::linked_git_common_dir(folder)?;
    let folder = dunce::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf());
    if !common.is_dir() || common.starts_with(&folder) {
        return None;
    }
    if !crate::thread::gitdir::back_reference(&common, &folder) {
        return None;
    }
    Some(common)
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
    this: &WeakEntity<Workspace>,
    provider: &str,
    adapter: Option<&AdapterRun>,
    env: &[(OsString, OsString)],
    environment: Option<ProgramEnvironment>,
    home: Option<PathBuf>,
    cx: &mut AsyncApp,
) -> Result<Option<OsString>> {
    let Some(adapter) = adapter.filter(|run| run.stem == "claude").cloned() else {
        return Ok(None);
    };
    let process_override = std::env::var_os(CLAUDE_CODE_EXECUTABLE);
    if has_claude_override(env, process_override.as_deref()) {
        return Ok(None);
    }
    let provider = provider.to_owned();
    Ok(runtime(this, cx)?
        .spawn_blocking(move || {
            claude_cli_executable(
                &provider,
                Some(&adapter),
                &[],
                None,
                environment.as_ref(),
                home.as_deref(),
            )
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
    adapter: Option<&AdapterRun>,
    env: &[(OsString, OsString)],
    process_override: Option<&OsStr>,
    environment: Option<&ProgramEnvironment>,
    home: Option<&Path>,
) -> Option<OsString> {
    let adapter = adapter.filter(|run| run.stem == "claude")?;
    if has_claude_override(env, process_override) {
        return None;
    }
    let (name, _) = kg_domain::split_program(line).ok()?;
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
    let minimum = minimum_claude_cli_version(adapter)?;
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

fn minimum_claude_cli_version(adapter: &AdapterRun) -> Option<Version> {
    if let (Some(data_dir), Some(version)) =
        (adapter.data_dir.as_deref(), adapter.version.as_deref())
    {
        let package_json = data_dir
            .join("adapters")
            .join(&adapter.stem)
            .join("versions")
            .join(version)
            .join("node_modules")
            .join(adapter.adapter.package)
            .join("package.json");
        if let Ok(text) = std::fs::read_to_string(package_json)
            && let Ok(meta) = serde_json::from_str::<serde_json::Value>(&text)
            && let Some(min) = meta
                .get("minimumClaudeCodeVersion")
                .and_then(serde_json::Value::as_str)
            && let Ok(parsed) = Version::parse(min)
        {
            return Some(parsed);
        }
    }
    Version::parse(MIN_CLAUDE_CLI_VERSION).ok()
}
