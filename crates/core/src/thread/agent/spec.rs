use super::Known;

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
const CURSOR_RESUME_FLAGS: &[&str] = &["--continue", "--new-session-id", "--resume"];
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
            Self::Cursor => AgentSpec {
                subcommands: CURSOR_SUBCOMMANDS,
                value_flags: CURSOR_VALUE_FLAGS,
                skill_roots: &[],
                resume_flags: CURSOR_RESUME_FLAGS,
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
