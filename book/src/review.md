# Review changes

Review is how you read what a thread changed and send comments back to its program. **Changes** in the panels lists those files. In a git folder, **Uncommitted** is the work not yet committed, and **Branch** is this branch against its base. Click a file, or **Open review**, to open the diff in the page. The review can also show **Last commit**. A folder that holds git repositories one level down shows one section per repository with changes, each with its worktree menu: the worktree pick belongs to the thread and lasts for the session, and the default is the checkout under the thread's folder. Repositories with no changes are listed in one muted line. A folder that is not git and holds no repository one level down says **Not a git folder.**

## Send comments to the program

1. Click a file.
2. Select a line, or drag across the line numbers.
3. Type a comment.
4. Click **Send review to terminal**, or **Send review to chat** in a chat thread, or press Cmd+Enter.

In a terminal thread kagan pastes the comments into the program. In a chat thread it puts them in the prompt box, under whatever you already typed. Either way it does not press Enter: edit them, then press Enter to send them.

If the program cannot take the comments, the terminal shows **Not sent**. Your comments stay.

**Discard comments** deletes comments you did not send.

## Preview a file

On the review, **Preview** opens that file in a **Preview** tab in the panels. Nothing in the tab is edited or saved. It shows text, Markdown, CSV, a PNG, or a JPEG. A file that is too large, or another kind, says why and shows nothing else. Markdown does not load images. An http or https link opens in the system browser.

```bash
kg preview show <path>
```

A relative path stays inside the thread's folder. Switching threads closes the tab.

### Previewing prototypes & `Run scripts`

In a Chat thread, an agent can reply with an inline **prototype** (`prototype` code fence via `kg-prototype`). Inline prototypes always render inert (`script-src 'none'`).

Click **Open in Preview** on an inline prototype to inspect it in the **Preview** tab. If the prototype needs inline JavaScript, click **`Run scripts`** in the Preview tab header to opt in (`script-src 'unsafe-inline'`, still with no network access, storage, navigation, or host bridge). Switching threads, changing the previewed page, or closing the tab immediately resets Preview back to inert.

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
