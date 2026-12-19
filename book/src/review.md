# Review changes

Review shows what a thread changed and sends comments back to its program. **Changes** in the panels lists the files. In a git folder, **Uncommitted** is uncommitted work and **Branch** is this branch against its base. Click a file, or **Open review**, to open the diff. The review can also show **Last commit**. A folder holding git repositories one level down shows one section per repository with changes, each with its worktree menu: the worktree pick belongs to the thread for the session and defaults to the checkout under the thread's folder. Repositories with no changes appear in one muted line. A non-git folder with no repository one level down says **Not a git folder.**

## Send comments to the program

1. Click a file.
2. Select a line, or drag across line numbers.
3. Type a comment.
4. Click **Send review to terminal** or **Send review to chat** in a chat thread, or press Cmd+Enter.

A terminal thread pastes comments into the program. A chat thread puts them in the prompt box under any existing text. Neither presses Enter: edit, then press Enter. If the program cannot take them, the terminal shows **Not sent** and comments stay. **Discard comments** deletes unsent comments.

## Preview a file

**Preview** on the review opens the file in a **Preview** tab. Nothing is edited or saved. It shows text, Markdown, CSV, PNG, or JPEG; a too-large file or another kind says why and shows nothing else. Markdown does not load images. An http or https link opens in the system browser.

```bash
kg preview show <path>
```

A relative path stays inside the thread's folder. Switching threads closes the tab.

### Previewing prototypes & `Run scripts`

In a Chat thread, an agent can reply with an inline **prototype** (`prototype` code fence via `kg-prototype`). Inline prototypes always render inert (`script-src 'none'`).

Click **Open in Preview** to inspect it in the **Preview** tab. To allow inline JavaScript, click **`Run scripts`** in the Preview header (`script-src 'unsafe-inline'`, still with no network access, storage, navigation, or host bridge). Switching threads, changing the previewed page, or closing the tab resets Preview to inert immediately.

## Review keys

| macOS | Windows and Linux | Action |
| --- | --- | --- |
| Cmd+Enter | Ctrl+Enter | Send review |
| J, K | J, K | Next file, previous file |
| N, P | N, P | Next change, previous change |
| Alt+] and Alt+[ | F8 and Shift+F8 | Next change, previous change |
| V | V | Mark the file as viewed |
| Cmd+F | Ctrl+F | Find in diff |
| Alt+Z | Alt+Z | Wrap lines |
| Alt+S | Alt+S | Side by side |
| Cmd+G, Cmd+Shift+G | Ctrl+G, Ctrl+Shift+G | Next match, previous match in a review search |
| Escape | Escape | Return to the terminal |

[Keyboard shortcuts](keys.md) lists the window keys.
