## Sub-features

- Terminal grid rendering, scrollback, wrapping, selection, copy-on-select, and OSC 8 links.
- Input/paste, special keys, and terminal resize/zoom.
- Extra terminals: new, list, select, close, and number shortcuts.
- Program lifecycle in a terminal thread: type, run, stop, exit code, restart, and screen restore.
- Local links printed by the program (Open localhost).

## How to get to it (user POV)

- Start a terminal thread (the default for `kg thread run`), or open a terminal thread row; the terminal fills the center.
- Click the grid and type; use the terminal toolbar/`Add panel` → Terminal for another terminal, and shortcuts for new/close/next/previous.
- Select text, release to copy, and use the local-link affordance when a program prints a local URL.

## Driving it with kg ui / kg browser

- Seed a thread with `--program "sleep 100000"` for layout checks, or a harmless program that prints known text; click the thread row and wait for the terminal title/screen label.
- Use `kg ui type`/`kg ui key` on the focused terminal and `kg thread screen <id>` (or `--json`) to read the host grid; compare expected output and exit state.
- For extra terminals use `kg thread terminal new/list/close` (or the UI controls) and check the tab/terminal strip.
- Selection copies to the clipboard when `terminal-copy-on-select` is on; verify through the app toast/selection state, not the host clipboard.

## Gotchas

- Synthetic keystrokes go through the window's dispatch; a program that waits for a real TTY or pixel timing still needs a settled screen snapshot.
- The terminal has its own font/theme tokens; offscreen captures need the settled frame before screenshotting.
- Programs spawned for a scene must be stopped before exit; `sleep` children can outlive a killed parent if cleanup is skipped.
- Cmd-click on a link opens the system browser (manual boundary); a synthetic click can check the menu/selection path instead.
- Restoring a settled screen after restart is a different proof from the live PTY; restart the isolated app and reopen the thread.
