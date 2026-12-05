# Keyboard shortcuts

The tables here are generated from the shortcut table that Settings → Keyboard and the command list
read, so the three cannot disagree; change a key in Settings → Keyboard, or with `kg keymap set`.
The notes around the tables are written by hand.

On Linux and Windows most Cmd chords become Ctrl+Shift, the focused surfaces take plain Ctrl, and an
action that would need a third modifier is a two-key chord. The table says the key each platform
binds. Alt is the Option key on macOS. A row that says **Not set** has no default key: run it from
the command list, or bind one in Settings → Keyboard.

Quit is Cmd+Q on macOS and Ctrl+Shift+Q on Linux and Windows; Close is Cmd+W on macOS and the
system's Alt+F4 elsewhere. Hide, Hide Others and Minimize are macOS menu keys, and Zoom has no
chord; the command list runs all six. Cmd+click (Ctrl+click on Linux and Windows) opens the link
under the pointer. On Linux and Windows, Ctrl+Shift+C copies terminal text and Ctrl+Shift+V pastes
it, and Ctrl alone goes to the terminal program except the few chords the window takes on purpose.

## Window keys

| macOS | Windows and Linux | Action | Where |
| --- | --- | --- | --- |
| Cmd+= | Ctrl+Shift+Up | Bigger terminal text | The window |
| Cmd+- | Ctrl+Shift+Down | Smaller terminal text | The window |
| Cmd+0 | Ctrl+Shift+0 | Actual terminal text size | The window |
| Cmd+N | Ctrl+Shift+N | New thread | The window |
| Ctrl+Tab | Ctrl+Tab | Next thread | The window |
| Ctrl+Shift+Tab | Ctrl+Shift+Tab | Previous thread | The window |
| Cmd+Shift+J | Ctrl+Shift+J | Next thread needing you | The window |
| Cmd+Shift+K | Ctrl+Shift+H | Previous thread needing you | The window |
| Cmd+1 | Ctrl+1 | Thread 1 | The window |
| Cmd+2 | Ctrl+2 | Thread 2 | The window |
| Cmd+3 | Ctrl+3 | Thread 3 | The window |
| Cmd+4 | Ctrl+4 | Thread 4 | The window |
| Cmd+5 | Ctrl+5 | Thread 5 | The window |
| Cmd+6 | Ctrl+6 | Thread 6 | The window |
| Cmd+7 | Ctrl+7 | Thread 7 | The window |
| Cmd+8 | Ctrl+8 | Thread 8 | The window |
| Cmd+9 | Ctrl+9 | Thread 9 | The window |
| Cmd+, | Ctrl+, | Settings | The window |
| Cmd+Alt+U | Ctrl+Shift+K, U | Provider usage | The window |
| Cmd+Alt+K | Ctrl+Shift+K, K | Skills | The window |
| Cmd+B | Ctrl+Shift+B | Show or hide left sidebar | The window |
| Cmd+\ | Ctrl+Shift+\ | Show or hide right sidebar | The window |
| Cmd+Shift+Y | Ctrl+Shift+Y | Show or hide activity log | The window |
| Cmd+Shift+A | Ctrl+Shift+A | Add project | The window |
| Cmd+Shift+L | Ctrl+Shift+L | Focus or cycle sections | The window |
| Ctrl+` | Ctrl+` | Focus terminal | The window |
| Cmd+Alt+B | Ctrl+Shift+K, B | Use built-in sidebar | The window |
| Cmd+Alt+V | Ctrl+Shift+K, V | Use built-in review | The window |
| Cmd+Alt+N | Ctrl+Shift+K, N | Use built-in chat | The window |
| Cmd+Shift+P | Ctrl+Shift+P | Command list | The window |
| Cmd+Shift+F | Ctrl+Shift+F | Search threads… | The window |
| Cmd+Shift+I | Ctrl+Shift+I | Saved prompts | The window |
| Cmd+T | Ctrl+Shift+T | New terminal | The window |
| Cmd+Shift+W | Ctrl+Shift+W | Close terminal | The window |
| Cmd+Shift+] | Ctrl+Page Down | Next terminal | The window |
| Cmd+Shift+[ | Ctrl+Page Up | Previous terminal | The window |
| Cmd+Alt+O | Ctrl+Shift+K, O | Open local link | The window |
| Not set | Not set | About kagan | The window |
| Not set | Not set | Show all | The window |
| Not set | Not set | Check for updates | The window |
| Not set | Not set | New theme… | The window |
| Not set | Not set | Open themes folder | The window |

## Thread keys

| macOS | Windows and Linux | Action | Where |
| --- | --- | --- | --- |
| Cmd+. | Ctrl+. | Stop thread | The window |
| Escape | Escape | Cancel the agent's reply | A chat |
| Cmd+Enter | Ctrl+Enter | Send chat | A chat |
| Cmd+Shift+Backspace | Ctrl+Shift+Backspace | Archive thread | The window |
| Cmd+Shift+D | Ctrl+Shift+D | Pin or unpin thread | The window |
| Cmd+Shift+M | Ctrl+Shift+M | Thread actions | The window |
| Cmd+Shift+S | Ctrl+Shift+S | Start again | The window |
| Cmd+Shift+R | Ctrl+Shift+R | Restore thread | The window |
| F2 | F2 | Rename thread… | The window |
| Not set | Not set | Save diagnostics | The window |

## New thread keys

| macOS | Windows and Linux | Action | Where |
| --- | --- | --- | --- |
| Cmd+Alt+P | Ctrl+Shift+K, P | Project folder | The window |
| Cmd+Alt+W | Ctrl+Shift+K, W | New worktree | The window |
| Cmd+Alt+R | Ctrl+Shift+K, R | Retry branches | The window |
| Cmd+Alt+L | Ctrl+Shift+K, L | Retry programs | The window |
| Cmd+Alt+C | Ctrl+Shift+K, C | Custom command | The window |
| Cmd+D | Ctrl+Shift+K, D | Pin saved program | The window |
| Cmd+Alt+E | Ctrl+Shift+K, E | Rename saved program | The window |
| Cmd+Alt+Backspace | Ctrl+Shift+K, Backspace | Delete saved program | The window |
| Cmd+Alt+S | Ctrl+Shift+K, S | Save program | The window |

## Review keys

| macOS | Windows and Linux | Action | Where |
| --- | --- | --- | --- |
| Cmd+Enter | Ctrl+Enter | Send review | A review |
| Alt+] | F8 | Next change | A review |
| Alt+[ | Shift+F8 | Previous change | A review |
| Cmd+F | Ctrl+F | Find in diff | A review |
| Alt+Z | Alt+Z | Wrap lines | A review |
| Cmd+G | Ctrl+G | Next match | A review |
| Cmd+Shift+G | Ctrl+Shift+G | Previous match | A review |

In the saved prompts list, Cmd+D stars the selected row, Cmd+Alt+Backspace deletes it, Cmd+Alt+N
starts a new one, and Cmd+Alt+S saves a draft. Off macOS press Ctrl+Shift+K, then D, Backspace, N or
S. Escape drops a draft before it closes the list.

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

A window shortcut must use Cmd, Alt, Ctrl+Shift, or an F key. The terminal needs the plain keys, so
the bare Control chords kagan accepts are Ctrl+Tab, Ctrl+backtick, Ctrl+Page Up, Ctrl+Page Down
and, off macOS, Ctrl+1 through Ctrl+9, Ctrl+comma and Ctrl+full stop.
kagan refuses a key that belongs to the program or to a different command.

```bash
kg keymap get
kg keymap set <id>:<command> <key>
kg keymap remove <id>:<command>
```

To take the key off a built-in shortcut, remove it in Settings → Keyboard, or run
`kg keymap remove <shortcut>`. `kg keymap set <shortcut> "" --reset` puts its default key back.

Settings → Keyboard lists plugin commands under the plugin name.
