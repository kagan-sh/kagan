# Keyboard shortcuts

On Linux and Windows, Cmd in this book means Ctrl+Shift. Cmd+N is Ctrl+Shift+N.

Quit (Cmd+Q) and Close (Cmd+W) are only on macOS. On Linux and Windows, Ctrl+Shift+C copies terminal text and Ctrl+Shift+V pastes it. Ctrl alone always goes to the terminal program. On macOS, Alt is the Option key.

## Window keys

| Key | Action |
| --- | --- |
| Cmd+N | New thread |
| Cmd+. | Stop thread |
| Cmd+Shift+S | Start again |
| Cmd+Shift+R | Restore thread |
| Cmd+Shift+M | Thread actions |
| Cmd+Shift+O | Add project |
| Cmd+Shift+Backspace | Archive thread |
| Cmd+Shift+P | Pin or unpin thread |
| Cmd+1 to Cmd+9 | Go to thread 1 to 9 |
| Cmd+Shift+] and Cmd+Shift+[ | Next thread, previous thread |
| Cmd+Alt+P | Project folder on the New thread screen |
| Cmd+Alt+W | New worktree on the New thread screen |
| Cmd+Alt+R | Retry branches on the New thread screen |
| Cmd+Alt+L | Retry programs on the New thread screen |
| Cmd+Alt+C | Custom command on the New thread screen |
| Cmd+T | New terminal in the thread's folder |
| Cmd+Alt+] and Cmd+Alt+[ | Move to the next terminal, the previous terminal |
| Cmd+Shift+W | Close the shown extra terminal |
| Cmd+Alt+O | Open the newest local link, such as localhost:3000 |
| Cmd+click (Ctrl+click on Linux and Windows) | Open the link under the pointer |
| Cmd+Alt+J | Next thread that needs you |
| Cmd+Shift+L | Move the keyboard focus to the left sidebar |
| F6 and Shift+F6 | Move the keyboard focus to the next section, the previous section (sidebar, center, right panels) |
| Cmd+B and Cmd+Backslash | Show or hide the left or right sidebar |
| Cmd+Shift+E | Show or hide the activity log at the bottom of the window |
| Cmd+Shift+A | Command list |
| Cmd+Alt+F | Search threads |
| Cmd+Shift+I | Saved prompts |
| Cmd+Enter | Send review |
| Cmd+F | Find in diff |
| Alt+] and Alt+[ | Next change, previous change |
| Alt+Z | Wrap lines |
| Cmd+G and Cmd+Alt+G | Next match, previous match in a review search |
| Cmd+, | Settings |
| Cmd+= and Cmd+- | Bigger or smaller terminal text |
| Cmd+0 | Actual terminal text size |
| Cmd+Alt+B | Use the built-in thread list |
| Cmd+Alt+V | Use the built-in review |

In the saved prompts list, Cmd+D stars the selected row, Cmd+Alt+Backspace deletes it, Cmd+Alt+N starts a new one, and Cmd+Alt+S saves a draft. Escape drops a draft before it closes the list. Ctrl+Shift replaces Cmd off macOS.

In the left sidebar, Up and Down move between rows. Enter or Space opens a thread. A new thread starts on its Title field, so Tab names it before choosing a program. In the terminal, Up and Down go to the program, and Tab belongs to it; F6 is the way out. In Settings, the section list takes the keyboard, Up and Down move in it, Enter opens a section, and Tab stays on the page. On the New thread screen, Escape returns to the thread that was on screen. F6 never leaves nothing focused: it passes over a section with no control, and on the New thread screen the center it reaches is the Title field.

[Review changes](review.md#review-keys) lists the review keys.

## Change a key

1. Open Settings → Keyboard.
2. Click **Change** or **Bind**.
3. Press the new key.

A key must use Cmd, Alt, Ctrl+Shift, or an F key. The terminal needs the plain keys. kagan does not save a key that belongs to a different command.

```bash
kg keymap get
kg keymap set <id>:<command> <key>
kg keymap remove <id>:<command>
```

To take the key off a built-in shortcut, remove it in Settings → Keyboard, or run `kg keymap remove <shortcut>`. `kg keymap set <shortcut> "" --reset` puts its default key back.

Settings → Keyboard lists plugin commands under the plugin name.
