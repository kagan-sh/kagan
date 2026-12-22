use std::path::Path;

const CLAUDE_PERMISSION_FLAGS: &[&str] = &[
    "--dangerously-skip-permissions",
    "--allow-dangerously-skip-permissions",
];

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
    pub(in crate::thread) skill_roots: &'static [&'static str],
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
                skill_roots: &[],
                resume_flags: CLAUDE_RESUME_FLAGS,
            },
            Self::Codex => AgentSpec {
                subcommands: &[],
                value_flags: &[],
                skill_roots: &[".agents/skills"],
                resume_flags: CODEX_RESUME_FLAGS,
            },
            Self::Kimi => AgentSpec {
                subcommands: KIMI_SUBCOMMANDS,
                value_flags: KIMI_VALUE_FLAGS,
                skill_roots: &[],
                resume_flags: KIMI_RESUME_FLAGS,
            },
            Self::OpenCode => AgentSpec {
                subcommands: OPENCODE_SUBCOMMANDS,
                value_flags: OPENCODE_VALUE_FLAGS,
                skill_roots: &[".opencode/skills"],
                resume_flags: OPENCODE_RESUME_FLAGS,
            },
            Self::Pi => AgentSpec {
                subcommands: PI_SUBCOMMANDS,
                value_flags: PI_VALUE_FLAGS,
                skill_roots: &[],
                resume_flags: PI_RESUME_FLAGS,
            },
        }
    }
}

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

// Claude takes no flag before a subcommand, so kagan adds nothing to a line that names one. Codex
// takes its flags before a subcommand, so its overrides always apply. The other programs take flags
// before a subcommand, and a subcommand line is not a conversation.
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
