use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use kg_domain::{EventKind, Link, NoticeSeverity, OpError, OpResult, ThreadId};
use serde_json::Value;

use crate::PluginRequest;
use crate::host::database::Result;
use crate::workspace::WorkspaceHandle;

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
    pub(crate) allow_native_subagents: bool,
}

pub(super) async fn variables(
    handle: &WorkspaceHandle,
    record: &kg_domain::Thread,
) -> Result<Vec<(OsString, OsString)>> {
    let (cli, socket, data_dir) = handle.update(|workspace, _| {
        (
            workspace.cli.clone(),
            workspace.socket.clone(),
            workspace.data_dir.clone(),
        )
    })?;
    // The person's variables come first, so kagan's own names are set after them.
    let mut env = crate::host::variables::for_project(&data_dir, &record.project_id)?;
    // The first call waits for the login shell, so it runs off the window's thread.
    let path = handle
        .runtime()?
        .spawn_blocking(kg_process::user_path)
        .await;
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
    handle: &WorkspaceHandle,
    record: &kg_domain::Thread,
    folder: &Path,
    start: Start,
) -> Result<Integration> {
    let env = variables(handle, record).await?;
    let (cli, data_dir, database, socket) = handle.update(|workspace, _| {
        (
            workspace.cli.clone(),
            workspace.data_dir.clone(),
            workspace.database.clone(),
            workspace.socket.clone(),
        )
    })?;
    let (on, allow_native_subagents) = database
        .call(|store| {
            Ok((
                store.setting(kg_domain::prefs::AGENT_INTEGRATION)? != Some(Value::Bool(false)),
                store.setting(kg_domain::prefs::ALLOW_NATIVE_SUBAGENTS)? == Some(Value::Bool(true)),
            ))
        })
        .await?;
    // The agent is the one the thread's line names, not the program that ends up running: an ACP
    // thread may start its agent through an adapter, and the adapter's files are the CLI's files.
    let (name, args) = kg_domain::split_program(&record.provider)
        .map_err(|error| OpError::Invalid(error.to_string()))?;
    let Some(known) = known(Path::new(&name)).filter(|&known| on && !subcommand(known, &args))
    else {
        // A closed workspace has no thread to clear.
        let _ = handle.update(|workspace, _| {
            if let Some(thread) = workspace.threads.get_mut(&record.id) {
                thread.instruct = None;
            }
        });
        return Ok(Integration {
            env,
            args: Vec::new(),
            hooks: false,
            note: None,
            plugin: None,
            allow_native_subagents,
        });
    };
    let setup = configure(Setup {
        handle,
        record,
        args: &args,
        folder,
        start,
        data_dir: &data_dir,
        cli: &cli,
        socket: socket.as_deref(),
        known: &known,
        allow_native_subagents,
    });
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
    record_integration_notices(handle, record, &known, hooks, notice, warning).await?;
    Ok(Integration {
        env,
        args: flags,
        hooks,
        note,
        plugin,
        allow_native_subagents,
    })
}

async fn record_integration_notices(
    handle: &WorkspaceHandle,
    record: &kg_domain::Thread,
    known: &Known,
    hooks: bool,
    notice: Option<&'static str>,
    warning: Option<String>,
) -> Result<()> {
    let mut notices = Vec::new();
    if matches!(known, Known::Claude) && record.link == Link::Terminal && !hooks {
        notices.push(EventKind::Notice {
            severity: NoticeSeverity::Info,
            text: "Turn hooks are off: this line sets its own --settings, so turns follow the window's spinner."
                .to_owned(),
        });
    }
    if let Some(text) = notice {
        notices.push(EventKind::Notice {
            severity: NoticeSeverity::Info,
            text: text.to_owned(),
        });
    }
    if let Some(text) = warning {
        notices.push(EventKind::Notice {
            severity: NoticeSeverity::Warning,
            text,
        });
    }
    if !notices.is_empty() {
        handle.events(record.id.clone(), notices).await?;
    }
    Ok(())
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
    handle: &'a WorkspaceHandle,
    record: &'a kg_domain::Thread,
    args: &'a [String],
    folder: &'a Path,
    start: Start,
    data_dir: &'a Path,
    cli: &'a Path,
    socket: Option<&'a OsStr>,
    known: &'a Known,
    allow_native_subagents: bool,
}

async fn configure(input: Setup<'_>) -> Result<Configured> {
    let Setup {
        handle,
        record,
        args: typed,
        folder,
        start,
        data_dir,
        cli,
        socket,
        known,
        allow_native_subagents,
    } = input;
    let id = record.id.0.as_str();
    let extra = collect_instruct(handle, record).await;
    let instructions = crate::instructions::for_thread(handle, &record.project_id).await?;
    let note = note_with(id, &instructions, &extra);
    let agent = data_dir.join("agent");
    let (kimi_home, home) = handle.update(|workspace, _| {
        (
            workspace.home_set("KIMI_CODE_HOME"),
            workspace.home_set(crate::host::program::home_variable()),
        )
    })?;
    let rt = handle.runtime()?;
    let (skills_root, _skills, skill_errors) =
        crate::skill::mirror(handle, agent.clone(), record.project_id.clone()).await?;
    let hooks = record.link == Link::Terminal && sets_hooks(*known, typed);
    let files = files::AgentFiles {
        hooks,
        allow_native_subagents,
        agent: &agent,
        id,
        folder,
        cli,
        socket,
        note: &note,
        skills_root: &skills_root,
        kimi_home: kimi_home.as_deref(),
        home: home.as_deref(),
    };
    write_agent_files(known, files, &rt).await?;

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
    let mut args = flags(*known, &files);
    // A terminal thread picks its conversation in its own arguments. An ACP thread's conversation
    // is its session, which the agent names over the protocol.
    let mut notice = None;
    if record.link == Link::Terminal {
        let (conversation, picked) =
            super::conversation::args(handle, known, record, typed, start).await?;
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
        // no session option for its multi-agent tools, so it keeps the MCP server's note.
        note: claude_chat.then_some(note),
        // A chat's launch command is fixed, so the skills folder a terminal `claude` line names
        // with `--plugin-dir` rides in the session's options.
        plugin: claude_chat.then(|| files::plugin_dir(&agent, &skills_root).to_path_buf()),
    })
}

// Claude reads `--settings` as an extra source, so a line that already sets one keeps its own and
// kagan's turn hooks are left out.
fn sets_hooks(known: Known, args: &[String]) -> bool {
    matches!(known, Known::Claude) && !args.iter().any(|arg| arg.starts_with("--settings"))
}

fn joined(warning: Option<String>, text: String) -> String {
    match warning {
        Some(previous) => format!("{previous}; {text}"),
        None => text,
    }
}

async fn collect_instruct(handle: &WorkspaceHandle, record: &kg_domain::Thread) -> String {
    let text = match handle
        .forward(PluginRequest::Instruct {
            thread_id: record.id.clone(),
            project_id: record.project_id.clone(),
        })
        .await
    {
        Ok(OpResult::Output(Some(text))) => text,
        _ => String::new(),
    };
    let instruct = (!text.is_empty()).then(|| text.clone());
    // A closed workspace has no thread to record it on.
    let _ = handle.update(|workspace, _| {
        if let Some(thread) = workspace.threads.get_mut(&record.id) {
            thread.instruct = instruct;
        }
    });
    text
}

pub(crate) use note::{note_in_mcp, note_with};

use super::conversation::Start;
use files::{environment, flags, write_agent_files};
use line::{known, subcommand};
pub(super) use spec::Known;

pub(crate) async fn forget(handle: &WorkspaceHandle, ids: Vec<ThreadId>) {
    let Ok(data_dir) = handle.read(|w, _| w.data_dir.clone()) else {
        return;
    };
    let Ok(rt) = handle.runtime() else {
        return;
    };
    rt.spawn_blocking(move || {
        for id in ids {
            let dir = files::thread_dir(&data_dir.join("agent"), &id.0);
            if let Err(error) = std::fs::remove_dir_all(&dir)
                && error.kind() != std::io::ErrorKind::NotFound
            {
                crate::log::error(format_args!("could not remove {}: {error}", dir.display()));
            }
        }
    })
    .await;
}
#[cfg(test)]
mod tests;

mod files {
    use std::ffi::{OsStr, OsString};
    use std::path::{Path, PathBuf};

    use serde_json::json;

    use crate::host::database::Result;
    use crate::runtime::Runtime;

    use super::spec::Known;

    #[derive(Clone, Copy)]
    pub(super) struct AgentFiles<'a> {
        pub(super) hooks: bool,
        pub(super) allow_native_subagents: bool,
        pub(super) agent: &'a Path,
        pub(super) id: &'a str,
        pub(super) folder: &'a Path,
        pub(super) cli: &'a Path,
        pub(super) socket: Option<&'a OsStr>,
        pub(super) note: &'a str,
        pub(super) skills_root: &'a Path,
        pub(super) kimi_home: Option<&'a Path>,
        pub(super) home: Option<&'a Path>,
    }

    pub(super) async fn write_agent_files(
        known: &Known,
        files: AgentFiles<'_>,
        runtime: &Runtime,
    ) -> Result<()> {
        let AgentFiles {
            hooks,
            agent,
            id,
            folder: _,
            cli,
            socket,
            note,
            skills_root: _,
            kimi_home: _,
            home: _,
            allow_native_subagents: _,
        } = files;
        match known {
            Known::Claude => {
                write_files(claude_files(agent, id, cli, socket, note, hooks), runtime).await
            }
            Known::Pi => write_files(pi_files(agent, id, note), runtime).await,
            Known::Codex | Known::Kimi | Known::OpenCode => Ok(()),
        }
    }

    pub(super) fn thread_dir(agent: &Path, id: &str) -> PathBuf {
        agent.join("threads").join(id)
    }

    pub(super) fn plugin_dir<'a>(agent: &'a Path, skills_root: &'a Path) -> &'a Path {
        skills_root.parent().unwrap_or(agent)
    }

    pub(super) fn flags(known: Known, files: &AgentFiles) -> Vec<OsString> {
        let AgentFiles {
            hooks,
            allow_native_subagents,
            agent,
            id,
            folder,
            cli,
            socket,
            note: _,
            skills_root,
            kimi_home,
            home,
        } = *files;
        match known {
            Known::Claude => {
                let thread = thread_dir(agent, id);
                let plugin = plugin_dir(agent, skills_root);
                let mut flags = vec![
                    OsString::from("--mcp-config"),
                    thread.join("mcp.json").into_os_string(),
                    OsString::from("--plugin-dir"),
                    plugin.to_path_buf().into_os_string(),
                    OsString::from("--append-system-prompt-file"),
                    note_path(agent, id).into_os_string(),
                ];
                if !allow_native_subagents {
                    flags.push(OsString::from("--disallowed-tools"));
                    flags.push(OsString::from("Task,Agent"));
                }
                if hooks {
                    flags.push(OsString::from("--settings"));
                    flags.push(claude_settings_path(agent, id).into_os_string());
                }
                flags
            }
            Known::Codex => {
                let mut flags = Vec::new();
                if !allow_native_subagents {
                    flags.push(OsString::from("--disable"));
                    flags.push(OsString::from("multi_agent"));
                    flags.push(OsString::from("--disable"));
                    flags.push(OsString::from("multi_agent_v2"));
                }
                flags.extend(codex_overrides(id, cli, socket));
                flags
            }
            Known::Kimi => kimi_skills(skills_root, folder, kimi_home, home),
            Known::Pi => vec![
                OsString::from("--skill"),
                skills_root.to_owned().into_os_string(),
                OsString::from("--append-system-prompt"),
                note_path(agent, id).into_os_string(),
            ],
            Known::OpenCode => Vec::new(),
        }
    }

    pub(super) fn kimi_skills(
        skills_root: &Path,
        folder: &Path,
        kimi_home: Option<&Path>,
        home: Option<&Path>,
    ) -> Vec<OsString> {
        let mut native = Vec::new();
        if let Some(home) = kimi_home {
            native.push(home.join("skills"));
        }
        if let Some(home) = home {
            native.push(home.join(".kimi-code/skills"));
            native.push(home.join(".kimi/skills"));
            native.push(home.join(".agents/skills"));
        }
        native.push(folder.join(".kimi-code/skills"));
        native.push(folder.join(".agents/skills"));
        let mut args = Vec::new();
        for dir in native.into_iter().filter(|dir| dir.is_dir()) {
            args.push(OsString::from("--skills-dir"));
            args.push(dir.into_os_string());
        }
        args.push(OsString::from("--skills-dir"));
        args.push(skills_root.to_owned().into_os_string());
        args
    }

    pub(super) fn environment(
        thread: &str,
        project: &str,
        environment: Option<&str>,
        cli: &Path,
        socket: Option<&OsStr>,
        path: Option<&OsString>,
    ) -> Vec<(OsString, OsString)> {
        let mut env = vec![
            (OsString::from("KG_THREAD_ID"), OsString::from(thread)),
            (OsString::from("KG_PROJECT_ID"), OsString::from(project)),
            (OsString::from("KG_CLI"), cli.as_os_str().to_owned()),
        ];
        if let Some(environment) = environment {
            env.push((
                OsString::from("KG_ENVIRONMENT_ID"),
                OsString::from(environment),
            ));
        }
        if let Some(socket) = socket {
            env.push((OsString::from("KG_SOCKET"), socket.to_owned()));
        }
        let folders = cli
            .parent()
            .map(Path::to_path_buf)
            .into_iter()
            .chain(path.into_iter().flat_map(std::env::split_paths));
        if let Ok(joined) = std::env::join_paths(folders) {
            env.push((OsString::from("PATH"), joined));
        }
        #[cfg(windows)]
        env.push((
            OsString::from("NoDefaultCurrentDirectoryInExePath"),
            OsString::from("1"),
        ));
        env
    }
    fn note_path(agent: &Path, id: &str) -> PathBuf {
        thread_dir(agent, id).join("note.txt")
    }

    fn claude_settings_path(agent: &Path, id: &str) -> PathBuf {
        thread_dir(agent, id).join("settings.json")
    }

    fn claude_files(
        agent: &Path,
        id: &str,
        cli: &Path,
        socket: Option<&OsStr>,
        note: &str,
        hooks: bool,
    ) -> Vec<(PathBuf, String)> {
        let mut files = vec![
            (
                thread_dir(agent, id).join("mcp.json"),
                mcp_config(id, cli, socket),
            ),
            (note_path(agent, id), note.to_owned()),
        ];
        if hooks {
            files.push((claude_settings_path(agent, id), claude_settings(cli)));
        }
        files
    }

    pub(super) fn claude_settings(cli: &Path) -> String {
        let hook = |phase: &str| {
            json!([{ "hooks": [{
            "type": "command",
            "command": cli.to_string_lossy(),
            "args": ["thread", "turn", phase],
        }] }])
        };
        json!({ "hooks": {
        "UserPromptSubmit": hook("start"),
        "Stop": hook("end"),
        "StopFailure": hook("end"),
    } })
        .to_string()
    }

    fn pi_files(agent: &Path, id: &str, note: &str) -> Vec<(PathBuf, String)> {
        vec![(note_path(agent, id), note.to_owned())]
    }

    async fn write_files(files: Vec<(PathBuf, String)>, runtime: &Runtime) -> Result<()> {
        runtime
            .spawn_blocking(move || {
                for (path, text) in files {
                    if let Some(parent) = path.parent() {
                        std::fs::create_dir_all(parent)?;
                    }
                    std::fs::write(path, text)?;
                }
                Ok(())
            })
            .await
    }

    fn mcp_config(id: &str, cli: &Path, socket: Option<&OsStr>) -> String {
        let mut server =
            json!({ "command": cli.to_string_lossy(), "args": ["mcp", "--thread", id] });
        if let Some(socket) = socket {
            server["env"] = json!({ "KG_SOCKET": socket.to_string_lossy() });
        }
        json!({ "mcpServers": { "kagan": server } }).to_string()
    }

    fn codex_overrides(id: &str, cli: &Path, socket: Option<&OsStr>) -> Vec<OsString> {
        let mut items = vec![
            format!("mcp_servers.kagan.command={}", toml(&cli.to_string_lossy())),
            format!(
                "mcp_servers.kagan.args=[{}, {}, {}]",
                toml("mcp"),
                toml("--thread"),
                toml(id)
            ),
        ];
        if let Some(socket) = socket {
            items.push(format!(
                "mcp_servers.kagan.env={{KG_SOCKET = {}}}",
                toml(&socket.to_string_lossy())
            ));
        }
        items
            .iter()
            .flat_map(|item| ["-c", item.as_str()])
            .map(OsString::from)
            .collect()
    }

    pub(super) fn toml(text: &str) -> String {
        if text.contains('\'') {
            format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
        } else {
            format!("'{text}'")
        }
    }
}

#[cfg(test)]
#[path = "agent/files_test.rs"]
mod files_test;

mod line {
    use std::path::Path;

    use super::spec::Known;

    const CLAUDE_PERMISSION_FLAGS: &[&str] = &[
        "--dangerously-skip-permissions",
        "--allow-dangerously-skip-permissions",
    ];

    pub(super) const AGENTS: &[(&str, Known)] = &[
        ("claude", Known::Claude),
        ("codex", Known::Codex),
        ("kimi", Known::Kimi),
        ("opencode", Known::OpenCode),
        ("pi", Known::Pi),
    ];

    pub(super) fn known(program: &Path) -> Option<Known> {
        let stem = program.file_stem()?.to_str()?;
        AGENTS
            .iter()
            .find(|(name, _)| *name == stem)
            .map(|(_, kind)| *kind)
    }

    pub(super) fn subcommand(known: Known, args: &[String]) -> bool {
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
}

pub(crate) mod note {
    use std::path::Path;

    use kg_domain::Link;

    use super::line::{known, subcommand};
    use super::spec::Known;

    pub(crate) fn note_with(id: &str, instructions: &str, extra: &str) -> String {
        let mut text = format!(
            "{}\n\nYou are running inside kagan thread {id}.",
            introduction()
        );
        append_instructions(&mut text, instructions);
        append_extra(&mut text, extra);
        text
    }

    fn append_instructions(text: &mut String, instructions: &str) {
        let instructions = instructions.trim();
        if instructions.is_empty() {
            return;
        }
        text.push_str("\n\n");
        text.push_str(instructions);
    }

    fn append_extra(text: &mut String, extra: &str) {
        if extra.is_empty() {
            return;
        }
        text.push_str("\n\n");
        text.push_str(extra);
    }

    fn introduction() -> &'static str {
        "You are running inside the kagan desktop IDE (thread `$KG_THREAD_ID`), not a bare shell. `kg` is on PATH; run `kg status --json` for context and `kg guide` for commands.\n\
     \n\
     - **Kagan first:** prefer kagan's built-in features and installed plugin tools (see your plugin tools and `kg-plugin-commands`) over your own built-in tools (subagents, browser, ask, timers, visuals, skills, config) unless the person explicitly asks for an external/system tool.\n\
     - **Subagents:** `kg thread run --parent-thread-id $KG_THREAD_ID` (`--environment reuse:$KG_ENVIRONMENT_ID` shares this folder) + `kg thread send` (a terminal child takes `kg thread paste --file`); never Task, Agent, or built-in subagent tools. End the turn to wait for a child; never use built-in wait timers/schedules, which keep the ACP turn stuck in `Working...`. Child ends arrive as `[kagan]` (`kg thread wait` blocks); read `kg-threads` first.\n\
     - **Questions:** `kg thread ask $KG_THREAD_ID <title> --option id=label` for structured choices over built-in ask tools or plain text lists.\n\
     - **Visuals:** prefer a matching installed plugin tool, else a fenced ```prototype HTML block inline in chat (runs no script; skill `kg-prototype`); never `/tmp/*.html` or ASCII art.\n\
     - **Browser:** `kg browser` (open/snapshot/click/screenshot of the page) unless the person explicitly asks for Playwright or their system browser (e.g. Chrome/Safari); otherwise never Playwright, osascript, or screencapture.\n\
     - **Schedules:** `kg automation` (including `--in <min>`) over `crontab`, `sleep`, or built-in timers; not for waiting on a child.\n\
     - **Skills / config / diffs / preview / UI:** `kg skill`, `kg theme` / `kg preference` / `kg keymap` / `kg instructions`, `kg diff`, `kg preview`, `kg ui` (snapshot/click/screenshot of the window) over editing `~/.claude/skills` or config files, `osascript`, or `screencapture`.\n\
     - **Approvals:** only the person approves plugin powers and `kg thread delete` in the app (`kg ui` cannot). Rename once via `kg thread rename`; report kagan bugs via `kg diagnostics export` + `kg thread ask`."
    }

    pub(crate) fn note_in_mcp(provider: &str, link: Link, note_in_session: bool) -> bool {
        let Ok((name, args)) = kg_domain::split_program(provider) else {
            return true;
        };
        if !matches!(known(Path::new(&name)), Some(Known::Claude))
            || subcommand(Known::Claude, &args)
        {
            return true;
        }
        match link {
            Link::Terminal => false,
            Link::Acp => !note_in_session,
        }
    }
}

mod spec {
    #[derive(Clone, Copy)]
    pub(in crate::thread) enum Known {
        Claude,
        Codex,
        Kimi,
        OpenCode,
        Pi,
    }

    pub(in crate::thread) struct AgentSpec {
        pub(in crate::thread) subcommands: &'static [&'static str],
        pub(in crate::thread) value_flags: &'static [&'static str],
        pub(in crate::thread) resume_flags: &'static [&'static str],
    }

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

    const CLAUDE_RESUME_FLAGS: &[&str] = &[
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
    ];
    const CODEX_RESUME_FLAGS: &[&str] = &["resume", "fork"];
    const KIMI_RESUME_FLAGS: &[&str] = &["--session", "-S", "--continue", "-c"];
    const OPENCODE_RESUME_FLAGS: &[&str] = &["--session", "-s", "--continue", "-c"];
    const PI_RESUME_FLAGS: &[&str] = &[
        "--session",
        "--session-id",
        "--continue",
        "-c",
        "--resume",
        "-r",
        "--fork",
        "--no-session",
    ];

    impl Known {
        pub(in crate::thread) const fn spec(self) -> AgentSpec {
            match self {
                Self::Claude => AgentSpec {
                    subcommands: CLAUDE_SUBCOMMANDS,
                    value_flags: &[],
                    resume_flags: CLAUDE_RESUME_FLAGS,
                },
                Self::Codex => AgentSpec {
                    subcommands: &[],
                    value_flags: &[],
                    resume_flags: CODEX_RESUME_FLAGS,
                },
                Self::Kimi => AgentSpec {
                    subcommands: KIMI_SUBCOMMANDS,
                    value_flags: KIMI_VALUE_FLAGS,
                    resume_flags: KIMI_RESUME_FLAGS,
                },
                Self::OpenCode => AgentSpec {
                    subcommands: OPENCODE_SUBCOMMANDS,
                    value_flags: OPENCODE_VALUE_FLAGS,
                    resume_flags: OPENCODE_RESUME_FLAGS,
                },
                Self::Pi => AgentSpec {
                    subcommands: PI_SUBCOMMANDS,
                    value_flags: PI_VALUE_FLAGS,
                    resume_flags: PI_RESUME_FLAGS,
                },
            }
        }
    }
}
