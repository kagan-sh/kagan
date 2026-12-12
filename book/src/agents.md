# Agents & usage

kagan runs external agent CLIs you already have installed—it includes no agent of its own and requires no kagan account.

## Supported agents

kagan discovers known agents on your `PATH`:

- `claude` (Claude Code)
- `codex` (Codex)
- `agy` (Antigravity CLI)
- `opencode` (OpenCode)
- `cursor-agent` (Cursor Agent)
- `pi` (Pi)
- `kimi` (Kimi Code)
- `amp`, `aider`, `goose`, `qwen`, `copilot`, `grok`, `cline`, `droid`

Claude Code and Codex always appear on the New thread screen even before you install them; other recognized agents appear once found on `PATH`. For `agy`, kagan also checks `~/.local/bin/agy` when it is not on your login `PATH`.

## Chat (ACP) vs. Terminal

On the New thread screen, **Run as** chooses how a thread runs:

- **Terminal**: runs the program in a full terminal emulator. Every agent and shell works here.
- **Chat**: runs the agent over the Agent Client Protocol (ACP) as a structured transcript with a prompt box, message queue, steering (`kg thread steer`), model/mode pickers, and inline prototypes.

Currently, **Chat (ACP)** is supported for `claude`, `codex`, `agy` (via `agy acp`), `opencode`, and `kimi`. Choosing Chat for an agent without an ACP adapter fails with `<program> has no ACP command`; switch **Run as** to **Terminal** for those programs.

### Antigravity CLI (`agy`)

1. Install `agy` so it is on `PATH` or at `~/.local/bin/agy`.
2. Sign in from a terminal with `agy login` (or click **Sign in…** in the Usage view if your session expired).
3. Start a thread with `agy` as **Chat** or **Terminal**. `agy` chat threads connect to `kg mcp` automatically; because `agy` launches through its ACP adapter without a skills-folder flag, it does not receive kagan's native skill folders.

## Provider usage

Open **Usage** from **kagan → Usage**, press `Cmd+Alt+U` (`Ctrl+Shift+K, U` on Windows and Linux), or run:

```bash
kg usage show
kg usage refresh
```

Supported providers:

- **Claude**: runs your installed `claude` CLI briefly to read current usage limits.
- **Codex**: reads your local Codex sign-in file and queries `chatgpt.com`.
- **Antigravity (`agy`)**: runs `agy usage --json` (10-second timeout) and displays 5-hour and weekly usage percentages and reset times. Hidden when `agy` is not installed; shows **Sign in…** when signed out or expired.

Nothing from Usage is saved to disk. Refreshes are cached for 2 minutes and throttled to once every 30 seconds. Turn Usage off at any time in Settings → General or with:

```bash
kg preference set usage-limits false
```

## Agent rules (`instructions.md`)

Add global rules in `<dataDir>/instructions.md` and per-project rules in `<project>/.kagan/instructions.md` (up to 16 KiB each). Edit them in **Settings → General → Agent rules** or via `kg instructions set`. When **Agent integration** is on, kagan passes those rules to `claude`, `codex`, `cursor-agent`, and `pi` at thread start.
