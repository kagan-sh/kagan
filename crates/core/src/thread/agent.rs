use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use gpui_kit::{AppContext as _, AsyncApp, WeakEntity};
use kg_domain::{EventKind, Link, NoticeSeverity, OpError, OpResult, ThreadId};
use serde_json::Value;

use crate::host::database::Result;
use crate::workspace::closed;
use crate::{PluginRequest, Workspace, skill};

use super::conversation;

// https://code.claude.com/docs/en/cli-reference: the commands in its table, and the aliases plugins and kill.
const CLAUDE_SUBCOMMANDS: &[&str] = &[
    "agents",
    "attach",
    "auth",
    "auto-mode",
    "daemon",
    "doctor",
    "gateway",
    "import",
    "install",
    "kill",
    "logs",
    "mcp",
    "plugin",
    "plugins",
    "purge",
    "remote-control",
    "respawn",
    "rm",
    "self-hosted-runner",
    "setup-token",
    "stop",
    "ultrareview",
    "update",
];

const CLAUDE_PERMISSION_FLAGS: &[&str] = &[
    "--dangerously-skip-permissions",
    "--allow-dangerously-skip-permissions",
];

// OpenCode 1.4.x, from `opencode --help`.
const OPENCODE_SUBCOMMANDS: &[&str] = &[
    "upgrade",
    "update",
    "uninstall",
    "acp",
    "api",
    "debug",
    "auth",
    "mcp",
    "plugin",
    "models",
    "stats",
    "mini",
    "run",
    "session",
    "service",
    "reload",
    "pair",
    "serve",
    "help",
];

// Pi, from `pi --help`.
const PI_SUBCOMMANDS: &[&str] = &[
    "install",
    "remove",
    "uninstall",
    "update",
    "list",
    "config",
    "auth",
    "mcp",
    "help",
];

// Kimi Code 2.4, from `kimi --help`.
const KIMI_SUBCOMMANDS: &[&str] = &[
    "export",
    "fork",
    "provider",
    "session",
    "acp",
    "web",
    "server",
    "rc",
    "remote",
    "login",
    "doctor",
    "vis",
    "install-desktop",
    "app",
    "migrate",
    "import-sessions",
    "upgrade",
    "update",
    "help",
];

// Options that take the next argument, so a value that looks like a subcommand is not one.
const OPENCODE_VALUE_FLAGS: &[&str] = &[
    "--server",
    "--session",
    "-s",
    "--prompt",
    "--log-level",
    "--completions",
];

const PI_VALUE_FLAGS: &[&str] = &[
    "--provider",
    "--model",
    "--api-key",
    "--system-prompt",
    "--append-system-prompt",
    "--mode",
    "--session",
    "--session-id",
    "--fork",
    "--session-dir",
    "--name",
    "-n",
    "--models",
    "--tools",
    "-t",
    "--exclude-tools",
    "-xt",
    "--thinking",
    "--extension",
    "-e",
    "--skill",
    "--prompt-template",
    "--theme",
    "--use-theme",
    "--export",
    "--tui-mode",
];

const KIMI_VALUE_FLAGS: &[&str] = &[
    "-S",
    "--session",
    "-m",
    "--model",
    "-p",
    "--prompt",
    "--output-format",
    "--skills-dir",
    "--agent",
    "--agent-file",
    "--add-dir",
];

// Cursor Agent 2026.10.22-27dcf5f, from `agent --help`. `agent` is that program too.
const CURSOR_SUBCOMMANDS: &[&str] = &[
    "about",
    "agent",
    "bedrock",
    "create-chat",
    "generate-rule",
    "help",
    "install-shell-integration",
    "login",
    "logout",
    "ls",
    "mcp",
    "models",
    "persist",
    "plugin",
    "resume",
    "rule",
    "status",
    "team",
    "uninstall-shell-integration",
    "update",
    "whoami",
    "worker",
];

// Options that take the next argument, so a subcommand after one is still seen.
const CURSOR_VALUE_FLAGS: &[&str] = &[
    "--add-dir",
    "--api-key",
    "--endpoint",
    "--header",
    "--mode",
    "--model",
    "--new-session-id",
    "--output-format",
    "--plugin-dir",
    "--sandbox",
    "--worktree",
    "--worktree-base",
    "--workspace",
    "-H",
    "-e",
    "-w",
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Start {
    First,
    Again,
}

pub(crate) struct Integration {
    pub(crate) env: Vec<(OsString, OsString)>,
    pub(crate) args: Vec<OsString>,
    /// The program reports its turns through a hook kagan set, so the watcher does not guess them.
    pub(crate) hooks: bool,
    /// The note a chat appends in its session, where a terminal line passes it in its flags.
    pub(crate) note: Option<String>,
    /// The plugin folder a chat's session offers its agent, where a terminal line names it with a
    /// `--plugin-dir` flag.
    pub(crate) plugin: Option<PathBuf>,
}

#[derive(Clone, Copy)]
pub(super) enum Known {
    Claude,
    Codex,
    Cursor,
    Kimi,
    OpenCode,
    Pi,
}

pub(super) struct AgentSpec {
    pub(super) subcommands: &'static [&'static str],
    pub(super) value_flags: &'static [&'static str],
    pub(super) skill_roots: &'static [&'static str],
    pub(super) resume_flags: &'static [&'static str],
}

impl Known {
    pub(super) const fn spec(self) -> AgentSpec {
        match self {
            Self::Claude => AgentSpec {
                subcommands: CLAUDE_SUBCOMMANDS,
                value_flags: &[],
                skill_roots: &[],
                resume_flags: &[
                    "-c",
                    "--continue",
                    "-r",
                    "--resume",
                    "--session-id",
                    "--fork-session",
                    "--from-pr",
                    "--teleport",
                    "-p",
                    "--print",
                    "--no-session-persistence",
                ],
            },
            Self::Codex => AgentSpec {
                subcommands: &[],
                value_flags: &[],
                skill_roots: &[".agents/skills"],
                resume_flags: &["resume", "fork"],
            },
            Self::Cursor => AgentSpec {
                subcommands: CURSOR_SUBCOMMANDS,
                value_flags: CURSOR_VALUE_FLAGS,
                skill_roots: &[],
                resume_flags: &["--continue", "--new-session-id", "--resume"],
            },
            Self::Kimi => AgentSpec {
                subcommands: KIMI_SUBCOMMANDS,
                value_flags: KIMI_VALUE_FLAGS,
                skill_roots: &[],
                resume_flags: &["--session", "-S", "--continue", "-c"],
            },
            Self::OpenCode => AgentSpec {
                subcommands: OPENCODE_SUBCOMMANDS,
                value_flags: OPENCODE_VALUE_FLAGS,
                skill_roots: &[".opencode/skills"],
                resume_flags: &["--session", "-s", "--continue", "-c"],
            },
            Self::Pi => AgentSpec {
                subcommands: PI_SUBCOMMANDS,
                value_flags: PI_VALUE_FLAGS,
                skill_roots: &[],
                resume_flags: &[
                    "--session",
                    "--session-id",
                    "--continue",
                    "-c",
                    "--resume",
                    "-r",
                    "--fork",
                    "--no-session",
                ],
            },
        }
    }
}

pub(super) async fn variables(
    this: &WeakEntity<Workspace>,
    record: &kg_domain::Thread,
    cx: &mut AsyncApp,
) -> Result<Vec<(OsString, OsString)>> {
    let (cli, socket) = this
        .update(cx, |workspace, _| {
            (workspace.cli.clone(), workspace.socket.clone())
        })
        .map_err(closed)?;
    let data_dir = this
        .update(cx, |workspace, _| workspace.data_dir.clone())
        .map_err(closed)?;
    // The person's variables come first, so kagan's own names are set after them.
    let mut env = crate::host::variables::for_project(&data_dir, &record.project_id)?;
    // The first call waits for the login shell, so it runs off the window's thread.
    let path = cx.background_spawn(async { kg_process::user_path() }).await;
    env.extend(environment(
        record.id.0.as_str(),
        record.project_id.0.as_str(),
        record.environment_id.as_ref().map(|id| id.0.as_str()),
        &cli,
        socket.as_deref(),
        path.as_ref(),
    ));
    Ok(env)
}

pub(crate) async fn integrate(
    this: &WeakEntity<Workspace>,
    record: &kg_domain::Thread,
    folder: &Path,
    start: Start,
    cx: &mut AsyncApp,
) -> Result<Integration> {
    let env = variables(this, record, cx).await?;
    let (cli, data_dir, database, socket) = this
        .update(cx, |workspace, _| {
            (
                workspace.cli.clone(),
                workspace.data_dir.clone(),
                workspace.database.clone(),
                workspace.socket.clone(),
            )
        })
        .map_err(closed)?;
    let on = database
        .call(|store| store.setting(kg_domain::prefs::AGENT_INTEGRATION))
        .await?
        != Some(Value::Bool(false));
    // The agent is the one the thread's line names, not the program that ends up running: an ACP
    // thread may start its agent through an adapter, and the adapter's files are the CLI's files.
    let (name, args) = kg_domain::split_program(&record.provider)
        .map_err(|error| OpError::Invalid(error.to_string()))?;
    let Some(known) = known(Path::new(&name)).filter(|known| on && !subcommand(known, &args))
    else {
        // A closed workspace has no thread to clear.
        let _ = this.update(cx, |workspace, cx| {
            if let Some(thread) = workspace.threads.get(&record.id) {
                thread.update(cx, |thread, _| thread.instruct = None);
            }
        });
        return Ok(Integration {
            env,
            args: Vec::new(),
            hooks: false,
            note: None,
            plugin: None,
        });
    };
    let setup = configure(
        Setup {
            this,
            record,
            args: &args,
            folder,
            start,
            data_dir: &data_dir,
            cli: &cli,
            socket: socket.as_deref(),
            known: &known,
        },
        cx,
    );
    let Configured {
        args: flags,
        notice,
        warning,
        hooks,
        note,
        plugin,
    } = match setup.await {
        Ok(configured) => configured,
        Err(error) => Configured {
            args: Vec::new(),
            notice: None,
            warning: Some(format!(
                "kagan could not set up the agent integration, so the program starts without it: {error}"
            )),
            hooks: false,
            note: None,
            plugin: None,
        },
    };
    let notice = notice.map(|text| (NoticeSeverity::Info, text.to_owned()));
    let mut notices = Vec::new();
    if matches!(known, Known::Claude) && record.link == Link::Terminal && !hooks {
        notices.push(EventKind::Notice {
            severity: NoticeSeverity::Info,
            text: "Turn hooks are off: this line sets its own --settings, so turns follow the window's spinner."
                .to_owned(),
        });
    }
    if let Some((severity, text)) = notice {
        notices.push(EventKind::Notice { severity, text });
    }
    if let Some(text) = warning {
        notices.push(EventKind::Notice {
            severity: NoticeSeverity::Warning,
            text,
        });
    }
    if !notices.is_empty() {
        Workspace::events(this, record.id.clone(), notices, cx).await?;
    }
    Ok(Integration {
        env,
        args: flags,
        hooks,
        note,
        plugin,
    })
}

struct Configured {
    args: Vec<OsString>,
    notice: Option<&'static str>,
    warning: Option<String>,
    hooks: bool,
    note: Option<String>,
    plugin: Option<PathBuf>,
}

struct Setup<'a> {
    this: &'a WeakEntity<Workspace>,
    record: &'a kg_domain::Thread,
    args: &'a [String],
    folder: &'a Path,
    start: Start,
    data_dir: &'a Path,
    cli: &'a Path,
    socket: Option<&'a OsStr>,
    known: &'a Known,
}

async fn configure(input: Setup<'_>, cx: &mut AsyncApp) -> Result<Configured> {
    let Setup {
        this,
        record,
        args: typed,
        folder,
        start,
        data_dir,
        cli,
        socket,
        known,
    } = input;
    let id = record.id.0.as_str();
    let extra = collect_instruct(this, record, cx).await;
    let instructions = crate::instructions::for_thread(this, &record.project_id, cx).await?;
    let note = note_with(id, &instructions, &extra);
    let rule = cursor_rule(&instructions, &extra);
    let agent = data_dir.join("agent");
    let kimi_home = this
        .update(cx, |workspace, _| workspace.home_set("KIMI_CODE_HOME"))
        .map_err(closed)?;
    let (skills_root, skills, skill_errors) =
        skill::mirror(this, agent.clone(), record.project_id.clone(), cx).await?;
    let hooks = record.link == Link::Terminal && sets_hooks(known, typed);
    let files = files::AgentFiles {
        hooks,
        agent: &agent,
        id,
        folder,
        cli,
        socket,
        note: &note,
        rule: &rule,
        skills_root: &skills_root,
        kimi_home: kimi_home.as_deref(),
    };
    write_agent_files(known, files, cx).await?;

    let roots = known.spec().skill_roots;
    let mut warning = None;
    if !skill_errors.is_empty() {
        let text = format!(
            "kagan could not use some skills: {}",
            skill_errors
                .iter()
                .take(3)
                .cloned()
                .collect::<Vec<_>>()
                .join("; ")
        );
        warning = Some(joined(warning, text));
    }
    if !roots.is_empty()
        && let Err(error) =
            files::link_skills(folder, &skills_root, &agent, &skills, roots, cx).await
    {
        let text = format!(
            "kagan could not offer the composed skills in {}: {error}",
            folder.display()
        );
        warning = Some(joined(warning, text));
    }
    let mut args = flags(known, &files);
    // A terminal thread picks its conversation in its own arguments. An ACP thread's conversation
    // is its session, which the agent names over the protocol.
    let mut notice = None;
    if record.link == Link::Terminal {
        let (conversation, picked) =
            conversation::args(this, known, record, typed, folder, start, cx).await?;
        args.extend(conversation);
        notice = picked;
    }
    let claude_chat = record.link == Link::Acp && matches!(known, Known::Claude);
    Ok(Configured {
        args,
        notice,
        warning,
        hooks,
        // A chat appends the note and refuses its own subagent in the session; a codex chat has
        // no session option for its multi-agent tools, so it keeps the MCP server's note (303).
        note: claude_chat.then_some(note),
        // A chat's launch command is fixed, so the skills folder a terminal `claude` line names
        // with `--plugin-dir` rides in the session's options (decision 446).
        plugin: claude_chat.then(|| files::plugin_dir(&agent, &skills_root).to_path_buf()),
    })
}

// Claude reads `--settings` as an extra source, so a line that already sets one keeps its own and
// kagan's turn hooks are left out.
fn sets_hooks(known: &Known, args: &[String]) -> bool {
    matches!(known, Known::Claude) && !args.iter().any(|arg| arg.starts_with("--settings"))
}

fn joined(warning: Option<String>, text: String) -> String {
    match warning {
        Some(previous) => format!("{previous}; {text}"),
        None => text,
    }
}

const AGENTS: &[(&str, Known)] = &[
    ("claude", Known::Claude),
    ("codex", Known::Codex),
    ("cursor-agent", Known::Cursor),
    ("agent", Known::Cursor),
    ("kimi", Known::Kimi),
    ("opencode", Known::OpenCode),
    ("pi", Known::Pi),
];

fn known(program: &Path) -> Option<Known> {
    let stem = program.file_stem()?.to_str()?;
    AGENTS
        .iter()
        .find(|(name, _)| *name == stem)
        .map(|(_, kind)| *kind)
}

// Claude takes no flag before a subcommand, so kagan adds nothing to a line that names one. Codex
// takes its flags before a subcommand, so its overrides always apply. A Cursor subcommand is not
// its conversation, so kagan adds nothing to that line either. The other programs take flags
// before a subcommand, and a subcommand line is not a conversation.
fn subcommand(known: &Known, args: &[String]) -> bool {
    let spec = known.spec();
    if spec.subcommands.is_empty() {
        return false;
    }
    if matches!(known, Known::Claude) {
        return args
            .iter()
            .find(|arg| !CLAUDE_PERMISSION_FLAGS.iter().any(|flag| arg == flag))
            .is_some_and(|arg| spec.subcommands.contains(&arg.as_str()));
    }
    first_word(args, spec.value_flags).is_some_and(|arg| spec.subcommands.contains(&arg))
}

// The first argument that is not a flag, past the values of `value_flags`.
fn first_word<'a>(args: &'a [String], value_flags: &[&str]) -> Option<&'a str> {
    let mut args = args.iter();
    while let Some(text) = args.next() {
        if text == "--" {
            return args.next().map(String::as_str);
        }
        if text.starts_with('-') {
            if !text.contains('=') && value_flags.contains(&text.as_str()) {
                args.next();
            }
            continue;
        }
        return Some(text);
    }
    None
}

async fn collect_instruct(
    this: &WeakEntity<Workspace>,
    record: &kg_domain::Thread,
    cx: &mut AsyncApp,
) -> String {
    let text = match crate::dispatch::forward(
        this,
        PluginRequest::Instruct {
            thread_id: record.id.clone(),
            project_id: record.project_id.clone(),
        },
        cx,
    )
    .await
    {
        Ok(OpResult::Output(Some(text))) => text,
        _ => String::new(),
    };
    let instruct = (!text.is_empty()).then(|| text.clone());
    // A closed workspace has no thread to record it on.
    let _ = this.update(cx, |workspace, cx| {
        if let Some(thread) = workspace.threads.get(&record.id) {
            thread.update(cx, |thread, _| {
                thread.instruct = instruct;
            });
        }
    });
    text
}

mod files;
pub(crate) mod note;

pub(crate) use note::{cursor_rule, note_in_mcp, note_with};

use files::{environment, flags, write_agent_files};

pub(crate) async fn forget(this: &WeakEntity<Workspace>, ids: Vec<ThreadId>, cx: &mut AsyncApp) {
    let Ok(data_dir) = this.update(cx, |workspace, _| workspace.data_dir.clone()) else {
        return;
    };
    cx.background_spawn(async move {
        for id in ids {
            let folder = files::thread_dir(&data_dir.join("agent"), &id.0);
            if let Err(error) = std::fs::remove_dir_all(&folder)
                && error.kind() != std::io::ErrorKind::NotFound
            {
                eprintln!("kg: could not remove {}: {error}", folder.display());
            }
        }
    })
    .await;
}
#[cfg(test)]
mod tests;
