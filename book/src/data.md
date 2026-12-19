# Your data and privacy

kagan has no account and no telemetry. Projects, threads, and plugin data stay on your computer. kagan checks for updates only when you ask, unless you enable automatic checks.

You choose the agents, programs, and plugins that may use the network. A thread program runs with your user account; a plugin runs only with the powers you approve.

## Where kagan writes

The data folder is `~/.kagan`. kagan reads `HOME` first and `USERPROFILE` second, so on Windows it is `%USERPROFILE%\.kagan` unless `HOME` is set. Set `KG_DATA_DIR` for another folder. `kg` finds the window through [the socket](#the-socket).

It holds projects, threads, history, git worktrees and Personal folders, installed skills, themes, and plugin data. A plugin script reads its own folder there as `process.dataDir`. Only you can read the folder and its database; kagan makes them private on every start, including folders older versions made.

kagan saves each thread's last terminal text without encryption, so pasted passwords or tokens can stay on disk. Delete the thread to remove its text.

## The socket

The socket connects `kg` to the window; it matters when `kg` cannot find the window, when `KG_DATA_DIR` is set, or when multiple copies run.

- With `KG_DATA_DIR` set and `KG_SOCKET` unset, the folder path becomes absolute. On macOS and Linux the socket is `<data folder>/kg.sock`; if too long for a local socket, `/tmp/kagan-<id>/kg.sock`, where `<id>` is a SHA-256 of the absolute folder path and that `/tmp` folder is private to you. On Windows the pipe is `kagan-<id>` from that path.
- Otherwise, macOS and Linux use `$XDG_RUNTIME_DIR/kagan/kg.sock` when `XDG_RUNTIME_DIR` is set.
- Else on macOS: `~/Library/Application Support/kagan/kg.sock`.
- Else on Linux: `$XDG_DATA_HOME/kagan/kg.sock`, or `~/.local/share/kagan/kg.sock`.
- Otherwise on Windows: a named pipe, `kagan-<your user name>`. It is not a file.
- `KG_SOCKET` names a different socket and wins over the data folder. On macOS and Linux the socket file is readable and writable only by you, and a folder you name for it under the data folder must also be private to you.

## Network

kagan uses the network only to fetch a git plugin or plugin index you add or update, and to check for and download a kagan update.

- **Check for updates** (kagan menu, command list, Settings → Updates, or `kg update check`) always works when run. It reads one signed file from the kagan releases on GitHub over HTTPS. A thread program can run `kg update check`, or turn on automatic checks.
- Automatic checks run at launch and daily, staying off until you turn on **Check automatically** in Settings → Updates (`kg preference set update-check true`).

Programs in threads can use the network. A plugin can use it only after you approve that power.

kagan runs each known agent on your `PATH` with `--version` to show its version: `claude`, `codex`, `agy`, `opencode`, `pi`, `amp`, `aider`, `goose`, `qwen`, `copilot`, `grok`, `kimi`, `cline`, and `droid`. It does not run other programs this way.

## Programs in threads

A program runs with your user access and environment variables, which can include API keys; run only programs you trust. kagan also passes variables you set in Settings or on a project's page, stored in `environment.json` in the data folder, readable only by you.

Each program also gets `kg`, which can control threads and the window but cannot answer an approval. Only you can approve a plugin install or more plugin powers, and only you can approve deleting a thread.

For Claude Code, Codex, and Pi, kagan adds a short note about kagan. Claude Code and Codex also get the `kg` tools. Claude Code starts with `--disallowed-tools Task,Agent`; Codex with `--disable multi_agent` and `--disable multi_agent_v2`; Pi gets the note on its system prompt. `<data folder>/instructions.md` is added to that note, then a project's `.kagan/instructions.md`; each file holds at most 16 KiB. Set them in Settings → General → Agent rules or with `kg instructions`. Claude Code, Codex, Kimi, OpenCode, and Pi get the composed skill folders in [Skills](skills.md). Turn this off in Settings → General.

## Plugins

A plugin gets only the powers you approve. [Plugins](plugins.md#install) covers powers and git credentials.

## Diagnostics

**Save diagnostics** in the thread menu, or `kg diagnostics export`, writes a file for a bug report with thread and plugin status, and no terminal text, thread titles, or environment variables.

## Update kagan

When a check finds a newer kagan, a line at the top names the version and links release notes. What you can do depends on your install:

- **Download (`.dmg`), Windows installer, or AppImage**: **Restart and install…** or **Install when kagan quits**. kagan downloads the update and checks its signature, refusing a list or file with a missing or mismatched signature. If kagan cannot write its folder (for example the dmg itself), it says so before downloading: move kagan to Applications first. Restart ends running programs, so kagan asks first and says how many. Only you can install an update; a thread program can run `kg update check` and `kg update status`, but not install or restart.
- **Homebrew**: run `brew upgrade --cask kagan`; the line has a button that copies it. kagan does not replace a Homebrew copy itself.
- **`.deb` or source build**: the line links to the release. Install the new `.deb`, or `git pull` and rebuild.

Before a big update, quit kagan and copy the data folder.

## Remove kagan

1. Push or copy any work you want from worktrees and Personal folders.
2. Quit kagan.
3. Remove the app:
   - Homebrew: `brew uninstall --cask kagan`.
   - Download: delete `/Applications/kagan.app` and `sudo rm /usr/local/bin/kg`.
   - Windows: uninstall kagan from Settings → Apps.
   - `.deb`: `sudo apt remove kagan`.
   - AppImage: delete the file.
   - Source: delete the clone and remove it from your `PATH`.
4. Delete the data folder, `~/.kagan`.
5. On macOS and Linux, delete the folder that has `kg.sock`.
6. In each repository you added, run `git worktree prune`.
7. Optionally delete the branches kagan made with `git branch -D`.
