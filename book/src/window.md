# The window

Three regions: the **thread list** on the left, the active **page** in the center, and the **panels** on the right when open.

- `Cmd+B` (`Ctrl+Shift+B` on Windows and Linux) hides or shows the thread list.
- `Cmd+Alt+B` (`Ctrl+Shift+K, B` on Windows and Linux) opens or closes the panels; `Escape` peels back the focused layer. Narrow windows overlay the panels instead of squeezing the page.
- Focus cycling (`F6`, `Cmd+Shift+L`, ``Ctrl+` ``) and Escape rules: [Keyboard shortcuts](keys.md#focus-and-escape).

## Use the window

1. Start or select a thread in the list; the center shows its chat or terminal.
2. Open **Changes** in the panels for the diff; [Review changes](review.md) sends comments back to the program.
3. Open **kagan** at bottom-left for **Usage**, **Skills**, **Automations**, **Manage plugins…**, and **Settings…**, and **Plugins** at bottom-right for plugin tools and pages.

## Thread list

The top bar holds **New thread** (`+`, `Cmd+N`), **Search threads** (`Cmd+Shift+F`, searches titles and terminal output), **List options** (sort by Current order or Attention, **Hide empty projects**, **Unread first**), and **Hide list** (`Cmd+B`).

Projects appear in your order, with **Personal** last:

- Drag a project header onto another to reorder (Personal stays last).
- **+** on a project starts a thread there.
- **Add project** at the bottom adds a folder.
- Right-click → **Remove project…** (stop its programs first). Your folder stays untouched; Personal cannot be removed.

Each thread row leads with a **seal** whose rim shows its state; the seal tooltip names the agent and state:

| Rim | Meaning |
| --- | --- |
| No rim | Idle, turn finished, or waiting at its prompt |
| Thin and turning | Working (holds still under reduced motion) |
| Full, with a soft glow | Needs your attention or answer |
| Hatched | Failed |
| Dashed | Stopped or ended |

- Child threads indent under their parent.
- `Up`/`Down` move between rows, `Enter` opens a thread, `Shift+F10` opens the row's menu without switching the active page.
- Pinned threads stay at the top of their project.
- When off-screen threads need you, a top banner jumps to the next (`Cmd+Shift+J`) or previous (`Cmd+Shift+K`) waiting thread.
- **Archived** (above Add project when any thread is archived) opens a searchable list with per-row **Restore** and **Delete**, plus **Delete all N…** (**Deleting…** while running; shrinks the database file).

## The list's foot

At the bottom:

- **kagan** opens **Usage** ([Agents & usage](agents.md#provider-usage)), **Skills** ([Skills](skills.md)), **Automations** ([Automations](automations.md)), **Manage plugins…**, and **Settings…**.
- **Plugins** opens the plugin shelf with each plugin's **Tool** or **Page** rows, plus **Manage plugins…**. Right-click a row (or `Shift+F10`) to hide it from the shelf without disabling the plugin. See [Plugins](plugins.md) and [Build a plugin](build-plugin.md).

Above the foot, a status line shows **Quiet** or **N working**:

- Click it (or `Cmd+Shift+Y`) for the **Activity log** (newest first: Finished, Stopped, Needs you, Failed, Installed).
- **Update available** / **Update ready** opens release notes and install actions.
- Plugins can show up to four short status lines here (toggle **Plugin status** in Settings → Installed).

## Page and header

The header shows the thread title, its project, and (for terminal threads) where it runs: `repo · worktree feat/x`, `repo · project folder`, or `repo · <personal folder>`. It holds the thread menu and **Restore** while archived. Chat threads show their branch under the composer.

- **Panels** (`Cmd+Alt+B`): opens/closes the right panels; shows **N waiting** or **N changed** when closed.
- **Stop** (`Cmd+.`): first row of the thread menu while running: **Stop agent** for a chat, **Stop** for a terminal. Ends the thread and its agent or program.
- **Cancel reply** (Escape): in a chat's prompt row while the agent answers; ends the reply and keeps the agent.
- **Thread menu** (`Cmd+Shift+M`): **Stop** or **Stop agent** while running, plugin commands with `"header": true`, then **Pin/Unpin**, **Archive**, **Rename…**, **Copy thread ID**, **Move to project**, **Notifications**, **New automation…**, and **Save diagnostics**.

Pages like Settings, Archived, Skills, Automations, or a diff review open in the center with their own title and **Close**.

## Panels

Drag the left edge to resize, or click **Full screen** in the tab row. When tabs overflow, **More panels (`+N`)** lists every tab plus **Open a panel…** for Browser, extra terminals, and closed plugin panels.

- **Changes**: uncommitted and branch files; click a file or **Open review** for the diff ([Review changes](review.md)).
- **Details**: folder path (with copy button), folder kind, program, branch, ahead/behind counts, last five commits (`kg thread details`).
- **Questions**: waiting approvals and questions (approvals first). Only you can approve plugin installs or thread/automation deletions. With a chat thread on screen, its question card appears inline in the chat instead.
- **Browser**: in-panel web view (`http`/`https`, including `localhost`) with Back, Forward, Reload, Open in system browser. Agents can drive it via `kg browser` (click **Take back page** to reclaim it). On Linux without an X11 `DISPLAY` (pure Wayland) it shows a notice instead; a Wayland-only `GDK_BACKEND` such as `GDK_BACKEND=wayland` also keeps the window Wayland-native and the panel shows that notice. On XWayland, an inherited `GDK_SCALE` above 1 is ignored and `KG_SCALE` sets the X11 UI scale.
- **Extra terminals**: a shell in the thread's folder (`Cmd+T`), switch tabs (`Cmd+Shift+]` / `Cmd+Shift+[`, or `Ctrl+Page Down` / `Ctrl+Page Up`), close with `Cmd+Shift+W` or `exit`.
- **Preview**: read-only viewer for text, Markdown, CSV/TSV tables, PNG/JPEG images (`kg preview show <path>`). For inline prototypes, click **`Run scripts`** in the Preview header to opt in to inline scripts; switching threads or closing resets Preview to inert. See [Review changes](review.md#previewing-prototypes--run-scripts).

## Thread & chat

The center page holds the selected thread's terminal or chat transcript:

- **Chat timeline**: hover or click the right-edge timeline to jump to a prompt, or press `Opt+Up` / `Opt+Down` between your prompts.
- **When a program ends**: the footer shows the exit reason and **Start again** (`Cmd+Shift+S`). Resume rules: [Threads](threads.md#stop-and-start-again).
- **Links**: `Cmd+click` (`Ctrl+click` on Windows and Linux) opens links in the terminal. When a program prints a local URL, click **Open localhost:3000** or press `Cmd+Alt+O` (`Ctrl+Shift+K, O`).

## Command list & saved prompts

- **Command list** (`Cmd+Shift+P` / `Ctrl+Shift+P`, or `kg window command-list`): type to filter, `Enter` to run.
- **Saved prompts** (`Cmd+Shift+I` / `Ctrl+Shift+I`, or `kg saved-prompt`): search by title or body, `Enter` sends to the active thread, `Cmd+D` stars, `Cmd+Alt+N` creates, `Cmd+Alt+S` saves, `Cmd+Alt+Backspace` deletes.

## Settings

`Cmd+,` (`Ctrl+,` on Windows and Linux) or **kagan → Settings…**:

- **General**: agent integration, notifications, ask before archiving, auto-delete archived threads (`delete-archived` / `delete-archived-days`), `branch-prefix`, `usage-limits`, `terminal-copy-on-select`, `terminal-links-browser`, `chat-links-browser`, global or per-project **Agent rules**, and **Environment variables** (`kg env`).
- **Appearance**: Theme, Mode, Density, UI font, Terminal font, Terminal text size.
- **Keyboard**: shortcuts grouped by context, with search, conflict detection, export, import.
- **Installed**: plugin updates, installed plugins, indexes, **Plugin status**, Sidebar/Review slot replacements.
- **Updates**: current version, **Check now**, **Check automatically** (off by default).

## Quit

**Quit** (`Cmd+Q` / `Ctrl+Shift+Q`) ends every running program, asking first if any are active. Closing the window leaves programs running in the background. `kg window quit` quits without asking.
