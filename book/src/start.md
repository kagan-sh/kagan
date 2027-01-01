# Get started

Install kagan, open a project, and start a thread. A thread runs one program, such as Claude Code, Codex, Antigravity CLI, or a shell, as a terminal or chat. Review changed files in the same window.

## Install

Download from [Releases](https://github.com/kagan-sh/kagan/releases), install on a Mac with Homebrew, or [build from source](#build-from-source).

- **macOS 11 or later**, Intel and Apple silicon: signed `.dmg`. [Download](#download) or [Homebrew](#homebrew).
- **Windows**: `.exe` installer ([Windows](#windows)).
- **Linux**, x86_64 and aarch64: `.deb` or AppImage ([Linux](#linux)).

### Download

On macOS 11 or later, Intel or Apple silicon:

1. Download the signed `.dmg` from [Releases](https://github.com/kagan-sh/kagan/releases).
2. Open it and drag `kagan.app` to `/Applications`.
3. Add `kg` to your `PATH`. Settings → General shows this command with a Copy button when `kg` is not found:

   ```bash
   sudo mkdir -p /usr/local/bin
   sudo ln -sf /Applications/kagan.app/Contents/MacOS/kg /usr/local/bin/kg
   ```

### Homebrew

```bash
brew tap kagan-sh/tap
brew trust --tap kagan-sh/tap
brew install --cask kagan-sh/tap/kagan
```

Homebrew 7 needs a tap outside `homebrew/cask` to be trusted; the first two commands trust this one, and the third installs `kagan.app` in `/Applications` and `kg` on `PATH`.

### Windows

1. Download `kagan_<version>_x64.exe` from [Releases](https://github.com/kagan-sh/kagan/releases).
2. Run the installer.

### Linux

The app needs WebKitGTK 4.1 and `libxkbcommon-x11.so.0` (`libwebkit2gtk-4.1-0` and `libxkbcommon-x11-0` on Debian and Ubuntu). The `.deb` asks for both; the AppImage uses system copies.


1. Download your architecture's file from [Releases](https://github.com/kagan-sh/kagan/releases): `kagan_<version>_amd64.deb`, `kagan_<version>_arm64.deb`, `kagan_<version>_x86_64.AppImage`, or `kagan_<version>_aarch64.AppImage`.
2. For `.deb`, install it (package `kagan`): `sudo apt install ./kagan_<version>_amd64.deb`.
3. For AppImage, make it executable and run it: `chmod +x kagan_<version>_x86_64.AppImage`.

For a headless Linux server with no X11, GTK, or WebKitGTK, download `kagan-headless_<ver>_linux_x86_64.tar.gz` or `kagan-headless_<ver>_linux_aarch64.tar.gz`, extract it, and install `kg`. Run `kg host install --listen 127.0.0.1:8766` (not with `sudo`) and connect from your Mac with [Remote sessions](remote.md).

### Build from source

1. Install Rust from [rustup.rs](https://rustup.rs). `rust-toolchain.toml` sets the version.
2. Install build tools:
   - macOS: Xcode command line tools (rustup already needs them)
   - Debian or Ubuntu:

     ```bash
     sudo apt-get install build-essential pkg-config curl \
       libfontconfig-dev libwayland-dev libxkbcommon-x11-dev \
       libx11-xcb-dev libssl-dev libzstd-dev libvulkan1 libasound2-dev \
       libwebkit2gtk-4.1-dev libgtk-3-dev
     ```

   - Windows: Visual Studio Build Tools with C++; MinGW for `dlltool` (`choco install mingw`).
3. Build and open kagan (the first build takes several minutes):

   ```bash
   git clone https://github.com/kagan-sh/kagan.git
   cd kagan
   cargo run -p kg --release
   ```

4. Put `kg` on your `PATH`. On macOS and Linux add this to your shell profile (adjust the clone path if not `$HOME/kagan`); on Windows add `target\release` to `Path`.

   ```bash
   export PATH="$HOME/kagan/target/release:$PATH"
   ```

Run `kg` to open kagan later. First start creates `~/.kagan`.

## Before you start

kagan runs external agent CLIs you install. Install and sign in to at least one agent (`claude`, `codex`, `agy`, `opencode`, etc.) on your `PATH` (or `~/.local/bin/agy`) before starting a thread. See [Agents & usage](agents.md) for setup and Chat vs. Terminal support.

## First thread

1. Click **Add project** at the end of the list and select a folder.
2. Type a name on the New thread screen, or leave it empty to keep the program's name.
3. Click a program's seal, or Tab to the row and use arrow keys, then Enter. Choose **Run as: Chat** or **Terminal** when supported.
4. Press **Start**.
5. Type in the terminal or chat prompt box.
6. Open the panels with Cmd+Alt+B (`Ctrl+Shift+K, B` on Windows and Linux), or click **Panels** in the page header, and choose **Changes**.

For a git repository, the thread gets its own worktree by default; your project folder does not change. Other choices: [Threads](threads.md#folders). Send comments to the program with [Review changes](review.md). [Keyboard shortcuts](keys.md) lists macOS, Windows, and Linux keys.

When the built-in window is not enough, [install a plugin](plugins.md) or [build one](build-plugin.md).

## Use `kg` from a terminal

Open kagan, then run:

```bash
# Check that kg works
kg project list
kg guide
kg help
```

On a headless Linux server, `kg` talks to `kg host` over the local socket (start it with `kg host install --listen 127.0.0.1:8766` or `kg host run --listen 127.0.0.1:8766`); no desktop window is needed. Connect from another computer with [Remote sessions](remote.md), and use `kg --host <alias>` for any command against that paired host.

`kg project list` shows projects and ids, `kg guide` explains terms, and `kg help` lists every command.

```bash
kg project add ~/code/my-app
kg thread run --project-id <project-id> --program claude
```

`kg project add` prints the new id. A missing program fails with `program claude was not found`.
