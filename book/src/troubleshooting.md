# Troubleshooting

Start here when the window or `kg` does not do what you expected.

## `kg` is not found

The macOS download does not put `kg` on your `PATH`. [Add the command link](start.md#download) from Settings → General, or install with Homebrew.

## A program does not start

When `kg` reports `program <name> was not found`, install that program so it is on your login `PATH` (for Antigravity CLI, kagan also checks `~/.local/bin/agy`) or select a different program.

When a setup script fails, read the error on the New thread screen. Correct the script, and click **Retry**. The program does not start until the script is successful.

## Chat mode says `<program> has no ACP command`

**Run as: Chat** requires an Agent Client Protocol (ACP) adapter (`claude`, `codex`, `agy`, `opencode`, or `kimi`). For other agents or custom commands, switch **Run as** to **Terminal**. See [Agents & usage](agents.md#chat-acp-vs-terminal).

## `agy` shows signed out or expired usage

Run `agy login` in a terminal, or click **Sign in…** directly in the **Usage** view (`Cmd+Alt+U` / `Ctrl+Shift+K, U`).

## Provider Usage times out or shows nothing

Antigravity (`agy usage --json`) has a 10-second timeout; **Retry** refreshes once the 30-second throttle window passes. If Usage is hidden or disabled, check that **Usage limits** is enabled in Settings → General (or run `kg preference set usage-limits true`).

## An automation paused itself

kagan automatically pauses an automation after **3 consecutive failed runs** and posts a notice in the activity log. Open **Automations** (`Cmd+Alt+A` / `Ctrl+Shift+K, A`) to inspect the last-run error, fix the prompt or program, and click **Resume**.

## `kg` cannot connect to the app

If `kg` reports that no kagan app is listening, make sure kagan is open, or check `KG_DATA_DIR` and `KG_SOCKET` if you run multiple instances. In scripts where you do not want `kg` to launch the GUI automatically, set `KG_NO_START=1`. See [Your data and privacy](data.md#the-socket).

## kagan does not remove a worktree

The worktree has files that git does not ignore. Commit the named files, delete them, or ignore them. Then click **Retry** (hover for the git error details). The branch and its commits stay.

## Browser tab shows a message on Linux Wayland

On Linux, the built-in Browser tab uses WebKitGTK over X11 (including XWayland) when `DISPLAY` is set. `GDK_BACKEND=wayland` keeps the window Wayland-native for crisp fractional scaling, and the Browser tab then shows its notice instead. On a pure Wayland session without `DISPLAY`, kagan shows a notice instead; use the external browser button to open the URL in your system browser.

## Review comments do not reach the program

This can occur after the program stops. Click **Start again**, and then send the review again. Your comments stay after **Not sent**.

## A plugin fails

In Settings → Installed, open **Details…**, and then **Logs**. A tool or a page that fails shows **Logs**, **Reload**, and **Disable**.

```bash
kg plugin logs <id> --follow
```

That command prints new log lines until you stop it.

When a plugin draws the thread list or the review, kagan uses the built-in version after a failure. kagan also uses the built-in version when you disable the plugin. Cmd+Alt+Shift+B restores the built-in thread list. Cmd+Alt+V restores the review.

## A theme has an error

[Themes](themes.md#make-your-own-theme) gives the procedure for a theme file that is not correct.

## Report a problem

[Your data and privacy](data.md#diagnostics) gives the procedure for the diagnostics file. Attach that file to a [GitHub issue](https://github.com/kagan-sh/kagan/issues).
