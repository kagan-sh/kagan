# Agents & usage

kagan runs external agent CLIs you install. It includes no agent and needs no kagan account.

## Supported agents

kagan discovers these on your `PATH`:

- `claude` (Claude Code), `codex` (Codex), `agy` (Antigravity CLI)
- `opencode` (OpenCode), `grok` (Grok), `pi` (Pi), `kimi` (Kimi Code)
- `amp`, `aider`, `goose`, `qwen`, `copilot`, `cline`, `droid`

Claude Code and Codex always appear on the New thread screen; other recognized agents appear once found on `PATH`. For `agy` and `grok`, kagan also checks `~/.local/bin` when absent from your login `PATH`.

## Chat (ACP) vs. Terminal

On the New thread screen, **Run as** picks how a thread runs:

- **Terminal**: a full terminal emulator. Every agent and shell works.
- **Chat**: the agent over Agent Client Protocol (ACP) or Pi's RPC mode, with a structured transcript, prompt box, message queue, steering (`kg thread steer`), model/mode pickers, and inline prototypes.

Chat supports `claude`, `codex`, `agy` (via `agy acp`), `opencode`, `kimi`, and `pi` (via `pi --mode rpc`). A Pi chat runs with the line's own flags, needs Pi 0.84 or later for `agent_settled`, and runs tool calls without approval questions because Pi asks none. For other agents, Chat fails with `<program> has no ACP command`; switch **Run as** to **Terminal**.

### Antigravity CLI (`agy`)

1. Install `agy` on `PATH` or at `~/.local/bin/agy`.
2. Run `agy login`, or click **Sign in…** in Usage if your session expired.
3. Start a thread with `agy` as **Chat** or **Terminal**. `agy` chat threads connect to `kg mcp` automatically; launched through its ACP adapter without a skills-folder flag, `agy` does not receive kagan's native skill folders.

## Provider usage

Open **Usage** from **kagan → Usage**, press `Cmd+Alt+U` (`Ctrl+Shift+K, U` on Windows and Linux), or run:

```bash
kg usage show
kg usage refresh
```

Providers:

- **Claude**: runs your installed `claude` CLI briefly for current limits.
- **Codex**: reads your local Codex sign-in file and queries `chatgpt.com`.
- **Antigravity (`agy`)**: runs `agy usage --json` (10-second timeout) and shows 5-hour and weekly percentages and reset times. Hidden without `agy`; shows **Sign in…** when signed out or expired.
- **OpenCode**: reads your OpenCode sign-in database or `auth.json` and queries `opencode.ai` for plan **Go**'s 5-hour, 7-day and monthly windows. Hidden without a sign-in; shows **Sign in…** (which runs `opencode auth login`) when the sign-in has expired.

Nothing from Usage is saved. Refreshes cache for 2 minutes and throttle to one per 30 seconds. Disable in Settings → General or with `kg preference set usage-limits false`.

## Agent rules (`instructions.md`)

Global rules live in `<dataDir>/instructions.md`; per-project rules in `<project>/.kagan/instructions.md` (up to 16 KiB each). Edit them in **Settings → General → Agent rules** or with `kg instructions set`. With **Agent integration** on, kagan passes them to `claude`, `codex`, and `pi` at thread start.
