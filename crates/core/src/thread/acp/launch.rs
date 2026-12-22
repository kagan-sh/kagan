use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use gpui::{AsyncApp, WeakEntity};
use kg_domain::{ChatProtocol, OpError, ThreadId};

use super::super::program::resolve_acp_in;
use crate::Workspace;
use crate::host::database::Result;
use crate::thread::agent::{self, Start};
use crate::thread::terminal::utf8_locale;
use crate::workspace::{closed, runtime};

use super::client::{Launch, Opening, Session};
use super::wire::{EnvVariable, McpServerStdio};

pub(super) async fn launch(
    this: &WeakEntity<Workspace>,
    record: &kg_domain::Thread,
    folder: &Path,
    start: Start,
    opening: Opening,
    cx: &mut AsyncApp,
) -> Result<Launch> {
    let environment = crate::host::program::program_environment_of(this, cx);
    let home = crate::host::program::program_home_of(this, cx);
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
