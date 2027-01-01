<h3 align="center">
  <img src="assets/brand/kagan-app-icon.svg" width="80" alt="" /><br />
  kagan
</h3>

<p align="center">An agentic IDE you extend by asking — built natively in Rust and GPUI.</p>

<p align="center">
  <img src="https://img.shields.io/github/downloads/kagan-sh/kagan/total?style=flat-square&labelColor=191d23&color=f2a171" alt="Downloads" />
  <img src="https://img.shields.io/github/v/release/kagan-sh/kagan?style=flat-square&labelColor=191d23&color=f2a171" alt="Latest release" />
  <img src="https://img.shields.io/github/actions/workflow/status/kagan-sh/kagan/ci.yml?branch=main&style=flat-square&labelColor=191d23&color=f2a171&label=CI" alt="CI" />
  <img src="https://img.shields.io/github/license/kagan-sh/kagan?style=flat-square&labelColor=191d23&color=f2a171" alt="Apache 2.0" />
</p>

<p align="center">
  <a href="https://kagan.sh/">Website</a> ·
  <a href="#install">Install</a> ·
  <a href="https://docs.kagan.sh/">Docs</a> ·
  <a href="https://github.com/kagan-sh/plugins">Plugins</a> ·
  <a href="https://github.com/kagan-sh/kagan/discussions">Discussions</a> ·
  <a href="https://www.youtube.com/@kagan_sh">YouTube</a>
</p>

A native cross-platform desktop IDE for Claude Code, Codex, OpenCode, and any coding agent — no Electron, no account, no telemetry. Your agent writes the plugins. You approve them.

<p align="center">
  <img src="assets/readme/window.svg" alt="The kagan window: a thread list on the night sky with Archived, Automations, Skills, Plugins and Settings in the sidebar footer, twin rounded cards for the active thread and its Changes and Details pane, and sidebar toggles at the top corners of the center header. A chat thread fixes a flaky test in its own worktree with the diff beside it. Then New plugin asks an agent for a kanban board, kagan shows what the plugin can do, and after Install the Plugins shelf lists Kanban as a page and the board opens." width="1000" />
</p>

- **Native Rust + GPUI**: fast GPU-rendered window on macOS, Windows, and Linux — not Electron.
- **Threads in isolated git worktrees**: run multiple agents in parallel via Chat (ACP / Pi RPC) for `claude`, `codex`, `agy`, `opencode`, `kimi`, `pi`, or Terminal for any CLI program.
- **Review & Preview**: inline diff comments sent back to the agent, built-in Browser driven by `kg browser`, and read-only Preview with opt-in `Run scripts`.
- **Remote sessions & Headless Linux**: run kagan on a headless Linux server and drive it from a Mac remote window or the `kg-phone` iOS companion over an encrypted, paired connection — no cloud account or relay.
- **Automations**: plain-English schedules, run history, and 3-failure auto-pause.
- **Plugins your agent writes**: JavaScript in an isolated QuickJS VM with per-power human approval — an agent can scaffold and test a plugin in a hidden preview window, and nothing runs in yours until you press **Install**.

Works with 14 agent programs (`claude`, `codex`, `agy`, `opencode`, `kimi`, `pi`, `grok`, `amp`, `aider`, `goose`, `qwen`, `copilot`, `cline`, `droid`). Free and open source under Apache 2.0.

## Install

### Download (macOS, Windows, Linux)

Grab the latest build from [GitHub Releases](https://github.com/kagan-sh/kagan/releases):

- **macOS 11+** (Apple Silicon & Intel): signed `.dmg` — drag `kagan.app` to `/Applications`, then add `kg` to `PATH` ([instructions](book/src/start.md#download)).
- **Windows**: `.exe` installer ([instructions](book/src/start.md#windows)).
- **Linux** (`x86_64` & `aarch64`): `.deb` or AppImage ([instructions](book/src/start.md#linux)).
  - Headless Linux server: `kagan-headless_<ver>_linux_*.tar.gz` — no X11, GTK, or WebKitGTK ([Remote sessions](book/src/remote.md)).

### Homebrew (macOS)

```bash
brew tap kagan-sh/tap
brew trust --tap kagan-sh/tap
brew install --cask kagan-sh/tap/kagan
```

Homebrew 7 requires trusting a tap outside `homebrew/cask`; the third command installs `kagan.app` in `/Applications` and adds `kg` to your `PATH`.

### Build from source

```bash
git clone https://github.com/kagan-sh/kagan.git
cd kagan
cargo run -p kg --release
```

See [prerequisites](book/src/start.md#build-from-source). The first build takes several minutes.

kagan is under active development and may make breaking changes. No account or telemetry. Update checks stay off until you enable them. Data lives in `~/.kagan` on macOS/Linux and `%USERPROFILE%\.kagan` on Windows ([Privacy](book/src/data.md)).

## Ecosystem

| Project | What it does |
|---|---|
| **[kagan-sh/plugins](https://github.com/kagan-sh/plugins)** | Official plugins (`kanban`, `canvas`, `vscodium`, `acp-registry`, `auto-name`) installable via `kg plugin install` |
| **[Vocodr](https://github.com/kagan-sh/vocodr)** ([vocodr.app](https://vocodr.app/)) | Local two-way voice & **Talk and Draw** for Claude Code, Codex, Cursor, Kagan, and any terminal agent (macOS Apple Silicon) |
| **[gpui-fast](https://github.com/kagan-sh/gpui-fast)** | Kagan's fork of `longbridge/gpui-fast` powering retained-mode GPU rendering and offscreen capture |

## Docs & Community

- [Documentation](https://docs.kagan.sh) · [Build a plugin](https://docs.kagan.sh/build-plugin.html)
- [GitHub Discussions](https://github.com/kagan-sh/kagan/discussions) · [YouTube demos](https://www.youtube.com/@kagan_sh)
- [Contributing](CONTRIBUTING.md) · [Apache 2.0](LICENSE)
