# Keyboard shortcuts

The tables here are generated from the shortcut table that Settings → Keyboard and the command list
read, so the three cannot disagree; change a key in Settings → Keyboard, or with `kg keymap set`.
The notes around the tables are written by hand.

On Linux and Windows most Cmd chords become Ctrl+Shift, and a few rows differ: the table says the key
each platform binds. Alt is the Option key on macOS. A row that says **Not set** has no default key:
run it from the command list, or bind one in Settings → Keyboard.

Quit (Cmd+Q), Close (Cmd+W), Hide (Cmd+H), Hide Others (Option+Cmd+H) and Minimize (Cmd+M) are the
macOS menu keys; Zoom is a Window menu action with no chord. Off macOS the five chords use the
platform key, Win on Windows and Super on Linux, which the system may take; the command list runs
all six. Cmd+click (Ctrl+click on Linux and Windows) opens the link under the pointer. On Linux and
Windows, Ctrl+Shift+C copies terminal text and Ctrl+Shift+V pastes it, and Ctrl alone always goes to
the terminal program.

## Window keys

| macOS | Windows and Linux | Action | Where |
| --- | --- | --- | --- |
| Cmd+= | Ctrl+Shift+= | Bigger terminal text | The window |
| Cmd+- | Ctrl+Shift+- | Smaller terminal text | The window |
| Cmd+0 | Ctrl+Shift+0 | Actual terminal text size | The window |
| Cmd+N | Ctrl+Shift+N | New thread | The window |
| Ctrl+Tab | Ctrl+Shift+] | Next thread | The window |
| Ctrl+Shift+Tab | Ctrl+Shift+[ | Previous thread | The window |
| Cmd+Shift+J | Ctrl+Shift+Alt+J | Next thread needing you | The window |
| Cmd+Shift+K | Ctrl+Shift+K | Previous thread needing you | The window |
| Cmd+1 | Ctrl+Shift+1 | Thread 1 | The window |
| Cmd+2 | Ctrl+Shift+2 | Thread 2 | The window |
| Cmd+3 | Ctrl+Shift+3 | Thread 3 | The window |
| Cmd+4 | Ctrl+Shift+4 | Thread 4 | The window |
| Cmd+5 | Ctrl+Shift+5 | Thread 5 | The window |
| Cmd+6 | Ctrl+Shift+6 | Thread 6 | The window |
| Cmd+7 | Ctrl+Shift+7 | Thread 7 | The window |
| Cmd+8 | Ctrl+Shift+8 | Thread 8 | The window |
| Cmd+9 | Ctrl+Shift+9 | Thread 9 | The window |
| Cmd+, | Ctrl+Shift+, | Settings | The window |
| Cmd+Alt+U | Ctrl+Shift+Alt+U | Provider usage | The window |
| Cmd+Alt+K | Ctrl+Shift+Alt+K | Skills | The window |
| Cmd+B | Ctrl+Shift+B | Show or hide left sidebar | The window |
| Cmd+\ | Ctrl+Shift+\ | Show or hide right sidebar | The window |
| Cmd+Shift+Y | Ctrl+Shift+E | Show or hide activity log | The window |
| Cmd+Shift+A | Ctrl+Shift+O | Add project | The window |
| Cmd+Shift+L | Ctrl+Shift+L | Focus or cycle sections | The window |
| Ctrl+` | Ctrl+` | Focus terminal | The window |
| Cmd+Alt+B | Ctrl+Shift+Alt+B | Use built-in sidebar | The window |
| Cmd+Alt+V | Ctrl+Shift+Alt+V | Use built-in review | The window |
| Cmd+Alt+N | Ctrl+Shift+Alt+N | Use built-in chat | The window |
| Cmd+Shift+P | Ctrl+Shift+A | Command list | The window |
| Cmd+Shift+F | Ctrl+Shift+Alt+F | Search threads… | The window |
| Cmd+Shift+I | Ctrl+Shift+I | Saved prompts | The window |
| Cmd+T | Ctrl+Shift+T | New terminal | The window |
| Cmd+Shift+W | Ctrl+Shift+W | Close terminal | The window |
| Cmd+Shift+] | Ctrl+Shift+Alt+] | Next terminal | The window |
| Cmd+Shift+[ | Ctrl+Shift+Alt+[ | Previous terminal | The window |
| Cmd+Alt+O | Ctrl+Shift+Alt+O | Open local link | The window |
| Not set | Not set | About kagan | The window |
| Not set | Not set | Show all | The window |
| Not set | Not set | Check for updates | The window |
| Not set | Not set | New theme… | The window |
| Not set | Not set | Open themes folder | The window |

## Thread keys

| macOS | Windows and Linux | Action | Where |
| --- | --- | --- | --- |
| Cmd+. | Ctrl+Shift+. | Stop thread | The window |
| Escape | Escape | Cancel the agent's reply | A chat |
| Cmd+Enter | Ctrl+Enter | Send chat | A chat |
| Cmd+Shift+Backspace | Ctrl+Shift+Backspace | Archive thread | The window |
| Cmd+Shift+D | Ctrl+Shift+P | Pin or unpin thread | The window |
| Cmd+Shift+M | Ctrl+Shift+M | Thread actions | The window |
| Cmd+Shift+S | Ctrl+Shift+S | Start again | The window |
| Cmd+Shift+R | Ctrl+Shift+R | Restore thread | The window |
| F2 | F2 | Rename thread… | The window |
| Not set | Not set | Save diagnostics | The window |

## New thread keys

| macOS | Windows and Linux | Action | Where |
| --- | --- | --- | --- |
| Cmd+Alt+P | Ctrl+Shift+Alt+P | Project folder | The window |
| Cmd+Alt+W | Ctrl+Shift+Alt+W | New worktree | The window |
| Cmd+Alt+R | Ctrl+Shift+Alt+R | Retry branches | The window |
| Cmd+Alt+L | Ctrl+Shift+Alt+L | Retry programs | The window |
| Cmd+Alt+C | Ctrl+Shift+Alt+C | Custom command | The window |
| Cmd+D | Ctrl+Shift+D | Pin saved program | The window |
| Cmd+Alt+E | Ctrl+Shift+Alt+E | Rename saved program | The window |
| Cmd+Alt+Backspace | Ctrl+Shift+Alt+Backspace | Delete saved program | The window |
| Cmd+Alt+S | Ctrl+Shift+Alt+S | Save program | The window |

## Review keys

| macOS | Windows and Linux | Action | Where |
| --- | --- | --- | --- |
| Cmd+Enter | Ctrl+Shift+Enter | Send review | A review |
| Alt+] | Alt+] | Next change | A review |
| Alt+[ | Alt+[ | Previous change | A review |
| Cmd+F | Ctrl+Shift+F | Find in diff | A review |
| Alt+Z | Alt+Z | Wrap lines | A review |
| Cmd+G | Ctrl+Shift+G | Next match | A review |
| Cmd+Shift+G | Ctrl+Shift+Alt+G | Previous match | A review |

In the saved prompts list, Cmd+D stars the selected row, Cmd+Alt+Backspace deletes it, Cmd+Alt+N
starts a new one, and Cmd+Alt+S saves a draft. Escape drops a draft before it closes the list.
Ctrl+Shift replaces Cmd off macOS there.

In the left sidebar, Up and Down move between rows. Enter or Space opens a thread. In the terminal,
Up and Down go to the program.

[Review changes](review.md#review-keys) lists the letters and arrows a review uses inside its body.

## Check the keymap

`kg keymap check` prints every pair of built-in and fixed shortcuts whose keys overlap, with both
names, and exits non-zero when it finds one. `kg keymap check --platform windows` checks the Windows
keys on any machine.

## Change a key

1. Open Settings → Keyboard.
2. Click **Change** or **Bind**.
3. Press the new key.

A window shortcut must use Cmd, Alt, Ctrl+Shift, or an F key. The terminal needs the plain keys.
Only Ctrl+Tab and Ctrl+backtick are taken bare, because a terminal reads neither.
kagan refuses a key that belongs to the program or to a different command.

```bash
kg keymap get
kg keymap set <id>:<command> <key>
kg keymap remove <id>:<command>
```

To take the key off a built-in shortcut, remove it in Settings → Keyboard, or run
`kg keymap remove <shortcut>`. `kg keymap set <shortcut> "" --reset` puts its default key back.

Settings → Keyboard lists plugin commands under the plugin name.
