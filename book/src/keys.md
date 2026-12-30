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
| Cmd+Alt+K | Ctrl+Shift+K, K | Skills | The window |
| Cmd+Alt+A | Ctrl+Shift+K, A | Automations | The window |
| Cmd+B | Ctrl+Shift+B | Show or hide left sidebar | The window |
| Cmd+Alt+B | Ctrl+Shift+K, B | Show or hide the panels | The window |
| Cmd+Shift+Y | Ctrl+Shift+Y | Show or hide activity log | The window |
| Cmd+Shift+A | Ctrl+Shift+A | Add project | The window |
| Cmd+Shift+L | Ctrl+Shift+L | Focus or cycle sections | The window |
| F6 | F6 | Focus next section | The window |
| Shift+F6 | Shift+F6 | Focus previous section | The window |
| Ctrl+` | Ctrl+` | Focus terminal | The window |
| Cmd+Shift+P | Ctrl+Shift+P | Command list | The window |
| Cmd+/ | Ctrl+Shift+/ | Shortcut sheet | The window |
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
| Not set | Not set | Copy theme… | The window |
| Not set | Not set | Open themes folder | The window |

## Thread keys

| macOS | Windows and Linux | Action | Where |
| --- | --- | --- | --- |
| Cmd+. | Ctrl+. | Stop thread | The window |
| Escape | Escape | Cancel the agent's reply | A chat |
| Cmd+Enter | Ctrl+Enter | Send chat | A chat |
| Cmd+F | Ctrl+F | Find in thread | A chat |
| Cmd+G | Ctrl+G | Next match in thread | A chat |
| Cmd+Shift+G | Ctrl+Shift+G | Previous match in thread | A chat |
| Alt+Down | Alt+Down | Next prompt in thread | A chat |
| Alt+Up | Alt+Up | Previous prompt in thread | A chat |
| Cmd+Shift+Backspace | Ctrl+Shift+Backspace | Archive thread | The window |
| Cmd+Shift+D | Ctrl+Shift+D | Pin or unpin thread | The window |
| Cmd+Shift+M | Ctrl+Shift+M | Thread actions | The window |
| Cmd+Shift+S | Ctrl+Shift+S | Start again | The window |
| Cmd+Alt+M | Ctrl+Shift+K, M | Edit and rerun message… | A chat |
| Cmd+Alt+T | Ctrl+Shift+K, T | Continue in a new thread | A chat |
| Cmd+Shift+R | Ctrl+Shift+R | Restore thread | The window |
| F2 | F2 | Rename thread… | The window |
| Cmd+Shift+E | Ctrl+Shift+E | Move thread to project… | The window |
| Not set | Not set | Save diagnostics | The window |
| Cmd+Shift+C | Ctrl+Shift+C | Copy thread ID | The window |

## New thread keys

| macOS | Windows and Linux | Action | Where |
| --- | --- | --- | --- |
| Cmd+Alt+P | Ctrl+Shift+K, P | Project folder | The new-thread form |
| Cmd+Alt+W | Ctrl+Shift+K, W | New worktree | The new-thread form |
| Cmd+Alt+R | Ctrl+Shift+K, R | Retry branches | The new-thread form |
| Cmd+Alt+L | Ctrl+Shift+K, L | Retry programs | The new-thread form |
| Cmd+Alt+C | Ctrl+Shift+K, C | Custom command | The new-thread form |
| Cmd+D | Ctrl+Shift+K, D | Pin saved program | The new-thread form |
| Cmd+Alt+E | Ctrl+Shift+K, E | Rename saved program | The new-thread form |
| Cmd+Alt+Backspace | Ctrl+Shift+K, Backspace | Delete saved program | The new-thread form |
| Cmd+Alt+S | Ctrl+Shift+K, S | Save program | The new-thread form |

## Review keys

| macOS | Windows and Linux | Action | Where |
| --- | --- | --- | --- |
| Cmd+Enter | Ctrl+Enter | Send review | A review |
| Alt+] | F8 | Next change | A review |
| Alt+[ | Shift+F8 | Previous change | A review |
| Cmd+F | Ctrl+F | Find in diff | A review |
| Alt+Z | Alt+Z | Wrap lines | A review |
| Alt+S | Alt+S | Side by side | A review |
| Cmd+G | Ctrl+G | Next match | A review |
| Cmd+Shift+G | Ctrl+Shift+G | Previous match | A review |

## Saved prompt keys

| macOS | Windows and Linux | Action | Where |
| --- | --- | --- | --- |
| Cmd+D | Ctrl+Shift+K, D | Star saved prompt | The saved prompts list |
| Cmd+Alt+N | Ctrl+Shift+K, N | New saved prompt | The saved prompts list |
| Cmd+Alt+Backspace | Ctrl+Shift+K, Backspace | Delete saved prompt | The saved prompts list |
| Cmd+E | Ctrl+Shift+K, E | Edit saved prompt | The saved prompts list |
| Cmd+Alt+S | Ctrl+Shift+K, S | Save saved prompt draft | The saved prompts list |

## Focus and Escape

- **Cycle sections:** `F6` / `Shift+F6` and `Cmd+Shift+L` (`Ctrl+Shift+L`) cycle focus between the thread list, the center page, and the panels. Hiding the thread list while no thread is open moves focus to **Show list** so keyboard focus is never lost.
- **Jump to work:** ``Ctrl+` `` jumps straight to the active terminal, chat prompt, or open question card.
- **Sidebar list:** `Up` and `Down` move between rows; `Enter` or `Space` opens a thread. In a terminal, `Up` and `Down` go to the program.
- **Escape peels one layer at a time:**
  1. Cancels a streaming chat reply.
  2. Closes an open menu, card, search overlay, or toast.
  3. Closes the focused Panels drawer.
  4. On **Archived**, a first `Escape` closes a page-raised delete question (leaving it waiting), and a second `Escape` closes the page.

## Keymap file and rules

- **Storage:** Every saved built-in key lives in `<dataDir>/keymap.json`, one map per context, so the window, a review, a chat, the new-thread form and the saved prompts list can each use the same key. A plugin command's key is stored with its plugin instead. kagan reads the file again when it changes, so an edit lands without a restart. Start from [`keymap.example.json`](keymap.example.json) by copying it into your data folder as `keymap.json`.
- **Shortcut sheet:** Lists every key grouped by where it applies and is read-only; typing narrows it by name or by key, and Escape closes it. The welcome screen prints the command list's and the shortcut sheet's keys while no thread is open.
- **Precedence & conflicts:** Settings → Keyboard groups rows by context. A window key can fire while a panel is open; a panel key wins while that panel has the keyboard. A key already held in the same context is refused, offering **Use <key>** (which clears the other action's key). A fixed system key such as **Quit** keeps its key in every context. Two actions in contexts that can be open at once may share a key; the screen in front gets the key.
- **Chords & modifiers:** A key is one chord or two, such as `secondary-k secondary-n` (the recorder waits one second for a second key). A window or new-thread shortcut must use Cmd, Alt, Ctrl+Shift, or an F key; a chat or review shortcut may use a named key such as Escape. Bare Control chords accepted by kagan are `Ctrl+Tab`, `Ctrl+backtick`, `Ctrl+Page Up`, `Ctrl+Page Down`, and (off macOS) `Ctrl+1`–`Ctrl+9`, `Ctrl+comma`, and `Ctrl+full stop`.

[Review changes](review.md#review-keys) lists the letters and arrows a review uses inside its body.

## Check the keymap

`kg keymap check` prints every pair of built-in shortcuts whose keys overlap in the same context, and
every key a fixed system key owns, with both names, and exits non-zero when it finds one. It
does not warn about keys in different contexts: Settings does, on both rows, for contexts that can
be open at once. `kg keymap check --platform windows` checks the Windows keys on any machine.

## Change a key

1. Open Settings → Keyboard. **All | Changed** narrows the list to the keys you changed; the search
   box beside it matches a shortcut's name or its key.
2. Click the keycap, or press Enter on a row, and press the new key, or a key and then the second
   one. Escape cancels and keeps the old key.
3. A key another shortcut already holds is a decision: the row says whose it is and offers **Use
   anyway**, which takes the key and leaves that shortcut with no key, or **Cancel**.
4. `…` on a row holds **Reset to default**, when the key differs from the default, and **Remove**.

```bash
kg keymap get
kg keymap set <shortcut> <key>
kg keymap set <shortcut> <key> --replace
kg keymap reset
kg keymap reset review
kg keymap export
kg keymap export ~/keys.json
kg keymap import ~/keys.json
```

To take the key off a built-in shortcut, use **Remove** in the row's `…` menu, or run
`kg keymap remove <shortcut>`. `kg keymap set <shortcut> "" --reset` puts its default key back.
`kg keymap reset` drops every saved key; `kg keymap reset <context>` drops one context's.
`kg keymap import` prints what changes and refuses a key another shortcut holds, unless `--force`.
Settings → Keyboard has **Export…**, **Import…**, **Reset all** and **Reset this context**.

Settings → Keyboard lists plugin commands under the plugin name.
