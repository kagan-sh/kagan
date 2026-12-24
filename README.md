<h3 align="center">
  <img src="assets/brand/kagan-app-icon.svg" width="80" alt="" /><br />
  kagan
</h3>

<p align="center">An IDE you extend by asking.</p>

<p align="center">
  <img src="https://img.shields.io/github/downloads/kagan-sh/kagan/total?style=flat-square&labelColor=191d23&color=f2a171" alt="Downloads" />
  <img src="https://img.shields.io/github/v/release/kagan-sh/kagan?style=flat-square&labelColor=191d23&color=f2a171" alt="Latest release" />
  <img src="https://img.shields.io/github/license/kagan-sh/kagan?style=flat-square&labelColor=191d23&color=f2a171" alt="Apache 2.0" />
</p>

<p align="center">
  <a href="#install">Install</a> · <a href="https://docs.kagan.sh/">Docs</a> · <a href="https://docs.kagan.sh/plugins.html">Plugins</a>
</p>

An agentic IDE for Claude Code, Codex, or any agent. Your agent writes the plugins. You approve them.

<p align="center">
  <img src="assets/readme/window.svg" alt="The kagan window: a thread list on the night sky with Archived, Automations, Skills, Plugins, Usage, and Settings in the sidebar footer, twin rounded cards for the active thread and its Changes and Details pane, and sidebar toggles at the top corners of the center header. A chat thread fixes a flaky test in its own worktree with the diff beside it. Then New plugin asks an agent for a kanban board, kagan shows what the plugin can do, and after Install the Plugins shelf lists Kanban as a page and the board opens." width="1000" />
</p>

- **Threads**: isolated git worktrees; Chat (ACP) for `claude`, `codex`, `agy`, `opencode`, `kimi`, or Terminal for any program.
- **Review & Preview**: inline diff comments back to the agent; opt-in `Run scripts`.
- **Automations**: plain-English schedules, run history, 3-failure auto-pause.
- **Usage**: live limits for Claude, Codex, Antigravity (`agy`), OpenCode Go.
- **Plugins**: JavaScript with per-power approval; nothing runs until you press Install.

Works with 14 agent programs, including Antigravity CLI, OpenCode, Grok, and GitHub Copilot CLI. Free and open source. No account. No telemetry.

## Install

From the [releases page](https://github.com/kagan-sh/kagan/releases) (recommended):

For macOS 11 or later:

1. Download the signed `.dmg`.
2. Move `kagan.app` to `/Applications`.
3. Add `kg` to your `PATH`. The `.dmg` does not add `kg`. [Instructions](book/src/start.md#download).

The releases page also has a Windows installer, plus a `.deb` and an AppImage for x86_64 and aarch64. [Windows and Linux](book/src/start.md).

From Homebrew:

```bash
brew tap kagan-sh/tap
brew trust --tap kagan-sh/tap
brew install --cask kagan-sh/tap/kagan
```

Homebrew 7 requires trusting a tap outside `homebrew/cask`; the third command installs `kagan.app` in `/Applications` and adds `kg` to your `PATH`.

Build from source:

```bash
git clone https://github.com/kagan-sh/kagan.git
cd kagan
cargo run -p kg --release
```

Read the [prerequisites](book/src/start.md#build-from-source). The first build takes several minutes.

kagan is new and may make breaking changes. No account or telemetry. Update checks are off until you enable them. Data lives in `~/.kagan` on macOS and Linux and `%USERPROFILE%\.kagan` on Windows. [Privacy](book/src/data.md).

## Docs

- [Documentation](https://docs.kagan.sh)
- [Contributing](CONTRIBUTING.md)
- [Apache 2.0](LICENSE)

---

<p align="center">
  <a href="https://www.star-history.com/#kagan-sh/kagan&type=date">
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=kagan-sh/kagan&type=date&theme=dark" />
      <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/svg?repos=kagan-sh/kagan&type=date" />
      <img alt="Star History" src="https://api.star-history.com/svg?repos=kagan-sh/kagan&type=date" width="600" />
    </picture>
  </a>
</p>
