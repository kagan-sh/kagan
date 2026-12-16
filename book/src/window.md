# The window

The kagan window has three regions: the **thread list** on the left, the active **page** in the center, and the **panels** on the right when open.

- `Cmd+B` (`Ctrl+Shift+B` on Windows and Linux) hides or shows the thread list.
- `Cmd+Alt+B` (`Ctrl+Shift+K, B` on Windows and Linux) opens or closes the panels, and `Escape` peels back the focused layer. On narrow windows the panels overlay the page instead of squeezing it.
- See [Keyboard shortcuts](keys.md#focus-and-escape) for focus cycling (`F6`, `Cmd+Shift+L`, ``Ctrl+` ``) and Escape rules.

## Use the window

1. Start or select a thread in the list. The center page shows that thread's chat or terminal.
2. Open **Changes** in the panels when you want the diff. [Review changes](review.md) sends comments back to the program.
3. Open **kagan** at the bottom-left for **Usage**, **Skills**, **Automations**, **Manage plugins…**, and **Settings…**, and **Plugins** at the bottom-right for plugin tools and pages.

## Thread list

The top bar holds **New thread** (`+`, `Cmd+N`), **Search threads** (`Cmd+Shift+F`, searches titles and terminal output), **List options** (sort by Current order or Attention, **Hide empty projects**, **Unread first**), and **Hide list** (`Cmd+B`).

Projects appear in your order, with **Personal** last:

- Drag a project header onto another to reorder it (Personal stays last).
- Click **+** on a project to start a thread in that project.
- Click **Add project** at the bottom of the list to add a folder.
- Right-click a project and choose **Remove project…** (stop its programs first). Your folder on disk stays untouched, and Personal cannot be removed.

Each thread row leads with a **seal** whose rim shows its state (the seal tooltip names the agent and state):

| Rim | Meaning |
| --- | --- |
| No rim | Idle, turn finished, or waiting at its prompt |
| Thin and turning | Working (holds still when reduced motion is enabled) |
| Full, with a soft glow | Needs your attention or answer |
| Hatched | Failed |
| Dashed | Stopped or ended |

- Child threads indent under their parent.
- Use `Up`/`Down` to move between rows, `Enter` to open a thread, and `Shift+F10` to open the row's menu (which acts on that row without switching the active page).
- Pinned threads stay at the top of their project.
- When threads need you off-screen, a banner at the top of the list lets you jump to the next (`Cmd+Shift+J`) or previous (`Cmd+Shift+K`) waiting thread.
- **Archived** (above Add project when a thread is archived) opens a searchable list with per-row **Restore** and **Delete**, plus **Delete all N…** (which shows **Deleting…** while running and shrinks the database file).

## The list's foot

At the bottom of the list:

- **kagan** opens **Usage** ([Agents & usage](agents.md#provider-usage)), **Skills** ([Skills](skills.md)), **Automations** ([Automations](automations.md)), **Manage plugins…**, and **Settings…**.
- **Plugins** opens the plugin shelf listing each plugin's **Tool** or **Page** rows, plus **Manage plugins…**. Right-click a row (or press `Shift+F10`) to hide it from the shelf without disabling the plugin. See [Plugins](plugins.md) and [Build a plugin](build-plugin.md).

Above the foot, a status line shows **Quiet** or **N working**:

- Click it (or press `Cmd+Shift+Y`) to open the **Activity log** (newest first: Finished, Stopped, Needs you, Failed, or Installed).
- **Update available** / **Update ready** opens release notes and install actions.
- Plugins can display up to four short status lines here (toggle **Plugin status** in Settings → Installed).

## Page and header

The page header shows the thread title, its project, and (for terminal threads) where it runs (`repo · worktree feat/x`, `repo · project folder`, or `repo · <personal folder>`). It holds the thread menu, and **Restore** while the thread is archived. Chat threads show their branch under the composer.

- **Panels** (`Cmd+Alt+B`): opens or closes the right panels; shows **N waiting** or **N changed** when closed.
- **Stop** (`Cmd+.`): the first row of the thread menu while the thread runs: **Stop agent** for a chat, **Stop** for a terminal. It ends the thread and its agent or program.
- **Cancel reply** (Escape): in a chat's prompt row while the agent answers, it ends the reply and keeps the agent.
- **Thread menu** (`Cmd+Shift+M`): **Stop** or **Stop agent** while running, plugin commands with `"header": true`, then **Pin/Unpin**, **Archive**, **Rename…**, **Copy thread ID**, **Move to project**, **Notifications**, **New automation…**, and **Save diagnostics**.

Pages like Settings, Archived, Skills, Automations, or a diff review open in the center with their own title and **Close** button.

## Panels

Drag the left edge of the panels to resize them, or click **Full screen** in the tab row to give them the whole window. When tabs overflow, **More panels (`+N`)** lists every tab plus **Open a panel…** for Browser, extra terminals, and closed plugin panels.

- **Changes**: lists uncommitted and branch files; click a file or **Open review** to inspect the diff. See [Review changes](review.md).
- **Details**: shows folder path (with copy button), folder kind, program, branch, ahead/behind counts, and the last five commits (`kg thread details`).
- **Questions**: lists waiting approvals and questions (approvals first). Only you can approve plugin installs or thread/automation deletions. When a chat thread is on screen, its question card appears inline in the chat instead.
- **Browser**: an in-panel web view (`http`/`https`, including `localhost`) with Back, Forward, Reload, and Open in system browser. Agents can drive it via `kg browser` (click **Take back page** to reclaim it). On Linux without an X11 `DISPLAY` (pure Wayland), the panel shows a notice instead. `GDK_BACKEND=wayland` also keeps the window Wayland-native, so the panel shows that notice.
- **Extra terminals**: open a shell in the thread's folder (`Cmd+T`), switch tabs (`Cmd+Shift+]` / `Cmd+Shift+[`, or `Ctrl+Page Down` / `Ctrl+Page Up`), and close with `Cmd+Shift+W` or `exit`.
- **Preview**: read-only viewer for text, Markdown, CSV/TSV tables, and PNG/JPEG images (`kg preview show <path>`). For inline prototypes, click **`Run scripts`** in the Preview header to opt in to inline scripts; switching threads or closing the tab resets Preview to inert. See [Review changes](review.md#previewing-prototypes--run-scripts).

## Thread & chat

The center page holds the selected thread's terminal or chat transcript:

- **Chat timeline**: hover or click the timeline along the right edge of a chat transcript to jump to any prompt, or press `Opt+Up` / `Opt+Down` to step between your prompts.
- **When a program ends**: the footer shows the exit reason and **Start again** (`Cmd+Shift+S`). See [Threads](threads.md#stop-and-start-again) for conversation resume rules.
- **Links**: `Cmd+click` (or `Ctrl+click` on Windows and Linux) opens links in the terminal. When a program prints a local URL, click **Open localhost:3000** or press `Cmd+Alt+O` (`Ctrl+Shift+K, O`).

## Command list & saved prompts

- **Command list** (`Cmd+Shift+P` / `Ctrl+Shift+P`, or `kg window command-list`): type to filter commands and press `Enter` to run.
- **Saved prompts** (`Cmd+Shift+I` / `Ctrl+Shift+I`, or `kg saved-prompt`): search stored prompts by title or body, `Enter` to send to the active thread, `Cmd+D` to star, `Cmd+Alt+N` to create, `Cmd+Alt+S` to save, and `Cmd+Alt+Backspace` to delete.

## Settings

Press `Cmd+,` (`Ctrl+,` on Windows and Linux) or choose **kagan → Settings…**:

- **General**: agent integration, notifications, ask before archiving, auto-delete archived threads (`delete-archived` / `delete-archived-days`), `branch-prefix`, `usage-limits`, `terminal-copy-on-select`, `terminal-links-browser`, and global or per-project **Agent rules** and **Environment variables** (`kg env`).
- **Appearance**: Theme, Mode, Density, UI font, Terminal font, and Terminal text size.
- **Keyboard**: every shortcut grouped by context, with search, conflict detection, export, and import.
- **Installed**: plugin updates, installed plugins, indexes, **Plugin status**, and Sidebar/Review slot replacements.
- **Updates**: current version, **Check now**, and **Check automatically** (off by default).

## Quit

**Quit** (`Cmd+Q` / `Ctrl+Shift+Q`) ends every running program (asking first if any are active). Closing the window leaves running programs alive in the background. `kg window quit` quits without asking.
