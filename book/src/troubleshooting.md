# Troubleshooting

Start here when the window or `kg` does not do what you expected.

## `kg` is not found

The macOS download does not add `kg` to your `PATH`. [Add the command link](start.md#download) from Settings → General, or install with Homebrew.

## A program does not start

When `kg` reports `program <name> was not found`, install it on your login `PATH` (for Antigravity CLI kagan also checks `~/.local/bin/agy`), or select another program.

If a setup script fails, read the error on the New thread screen, fix the script, and click **Retry**. The program waits for the script to succeed.

## Chat mode says `<program> has no ACP command`

**Run as: Chat** needs an agent with an Agent Client Protocol (ACP) chat command: `claude`, `codex`, `agy`, `opencode`, or `kimi`. For other agents or custom commands, switch **Run as** to **Terminal**. See [Agents & usage](agents.md#chat-acp-vs-terminal).

## `agy` shows signed out or expired usage

Run `agy login` in a terminal, or click **Sign in…** in **Usage** (`Cmd+Alt+U` / `Ctrl+Shift+K, U`).

## Provider Usage times out or shows nothing

Antigravity (`agy usage --json`) has a 10-second timeout; **Retry** works after the 30-second throttle window. If Usage is hidden, check that **Usage limits** is enabled in Settings → General (`kg preference set usage-limits true`).

## An automation paused itself

kagan pauses an automation after **3 consecutive failed runs** and posts an activity log notice. Open **Automations** (`Cmd+Alt+A` / `Ctrl+Shift+K, A`), inspect the last-run error, fix the prompt or program, and click **Resume**.

## `kg` cannot connect to the app

If `kg` reports that no kagan app is listening, make sure kagan is open, or check `KG_DATA_DIR` and `KG_SOCKET` if you run multiple instances. To stop `kg` from launching the GUI automatically in scripts, set `KG_NO_START=1`. See [Your data and privacy](data.md#the-socket).

## kagan does not remove a worktree

The worktree has files git does not ignore. Commit, delete, or ignore the named files, then click **Retry** (hover for git error details). The branch and its commits stay.

## Browser tab shows a message on Linux Wayland

On Linux, the Browser tab uses WebKitGTK over X11 (including XWayland) when `DISPLAY` is set and `GDK_BACKEND` allows x11, including the stock `GDK_BACKEND=wayland,x11,*` fallback list. Under XWayland, an inherited `GDK_SCALE` above 1 is ignored so the window is not doubled; set `KG_SCALE` (for example `KG_SCALE=1.25` or `KG_SCALE=2`) to choose the X11 UI scale. `GDK_BACKEND=wayland` keeps the window Wayland-native for crisp fractional scaling, and the Browser tab then shows its notice instead. On pure Wayland without `DISPLAY`, kagan shows a notice instead; use the external browser button to open the URL in your system browser.

## Review comments do not reach the program

This can happen after the program stops. Click **Start again**, then send the review again. Your comments stay after **Not sent**.

## A plugin fails

In Settings → Installed, open **Details…**, then **Logs**. A failed tool or page shows **Logs**, **Reload**, and **Disable**.

```bash
kg plugin logs <id> --follow
```

This prints new log lines until you stop it.

When a plugin draws the thread list or review, kagan uses the built-in version after a failure or when you disable the plugin. Cmd+Alt+Shift+B restores the built-in thread list; Cmd+Alt+V restores the review.

## A theme has an error

[Themes](themes.md#make-your-own-theme) gives the procedure for an incorrect theme file.

## Report a problem

[Your data and privacy](data.md#diagnostics) gives the procedure for the diagnostics file. Attach it to a [GitHub issue](https://github.com/kagan-sh/kagan/issues).
