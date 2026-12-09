# The window

The window is the night sky: the **thread list** at the left, one lifted **page** for the work, and the **panels** on the sky at the page's right while they are open.

Cmd+B hides the list, and the page fills the window. Cmd+Alt+B opens or closes the panels. Escape closes the panels. On a narrow window the panels draw over the page instead of squeezing it.

## Use the window

1. Start or select a thread in the list. The page shows that thread's chat or terminal. Type to the program there.
2. Open **Changes** in the panels when you want the diff. [Review changes](review.md) sends comments back to the program.
3. Use the list's foot for **Skills**, **Automations**, plugin tools and pages, **Manage plugins**, and Settings.

The rest of this page is each part of that window.

## Thread list

The top row holds **New thread** (+), **Search threads**, and **Hide list**, beside the macOS window buttons. It is the only chrome on the left; the list itself has no panel fill.

- **New thread** opens the new-thread screen in the page. It is also Cmd+N.
- **Search threads** finds a thread by title and by the text its program printed. It is also Cmd+Shift+F.
- **Hide list** hides the list. It is also Cmd+B.

Projects follow in your order, with Personal last. Each project shows its threads under it. Drag a project header onto another to move it: the top half of the target places it before, the bottom half after. Personal cannot be dragged.

- **+** on a project, or **New thread** at the top, starts a thread in that project.
- **Add project** in the foot adds a folder.
- Right-click a project and choose **Remove project…**. Stop its programs first.

kagan forgets a removed project and its threads. Your folder stays. You cannot remove Personal.

Each thread row leads with a 16 px **seal**: the mark of what runs the thread inside a circle whose rim names its state. The agent's own mark leads a thread an agent runs; a terminal or chat glyph leads a thread with no bundled mark. The title follows, then a pin when the thread is pinned.

| Rim | Meaning |
| --- | --- |
| No rim | Nothing needs you: the program is idle, its turn is done, or it waits at its prompt |
| Thin and turning | The program is working; it holds still when the system asks for reduced motion |
| Full, with a soft glow | The thread needs you |
| Hatched | The thread failed |
| Dashed | The program stopped or ended |

A finished turn and an idle program look alike, because the rim names what needs you, not what has finished. A turn that waits on your answer is **needs you**, not working. No state depends on color alone: each rim has its own shape, and the seal's tooltip names the agent and the state.

A child thread is indented under its parent. Deeper levels share the third indent. A selected row fills with the raised color. Up and Down move between rows without opening them; Enter opens the thread. Each row is one Tab stop; its hover controls are reached with a pointer.

A thread's menu on its row acts on that row and leaves the page as it is. **Rename** shows the row first.

**List options** at the end of the foot opens Current order or Attention, newest first, **Hide empty projects**, and **Unread first**. Pinned threads stay first. The choices are preferences.

When a thread needs you and its row is not in view, or when two or more wait, one line at the top of the list names the next thread, or says **N need you**, in the needs color. Click it, or press Shift+Cmd+J, to open that thread. Shift+Cmd+K opens the previous one. The one you are viewing is left out.

**Archived** in the foot lists archived threads in a searchable page. **Restore** brings one back. Its program stays stopped. **Delete archived…** deletes every archived thread and its history after one question that names them, how much history goes, and any personal folder it would destroy; while it runs the page says **Freeing space…**, and it shrinks the database file when there is room for it.

## The list's foot

The foot of the list is one row of small icons, and it never wraps: when there are more icons than fit, the extra ones go behind a **…**.

From left to right it holds **Add project**, **usage** when you use it, **Archived**, **Skills**, **Automations**, one icon per plugin, **Manage plugins**, **List options**, and **Settings**. Each icon has a tooltip with its name and its key when it has one.

Right-click a plugin's icon to hide it; **Settings → Installed** lists it with **Show** to bring it back. The plugin keeps working, and its commands and pages stay reachable.

Above that row, the foot shows what is happening:

- **N working** means N threads' programs are busy with a reply. Click it, or press Shift+Cmd+Y, to open the activity log: a card above the foot with what happened, newest first. A row says **Finished**, **Stopped**, **Needs you**, **Failed: exit 1**, or **Installed** with the plugin's name; a turn starting is never a row. Eight rows show, then the card scrolls. Enter opens that thread, **Clear** empties the list, and Escape closes it. With nothing in it, the line is not shown; the key still opens the log.
- **Update available** means a check found a newer kagan, and **Update ready** means it is downloaded. The Update menu offers Release notes, then Install, Copy command, or Restart and install…, and Not now.
- **Waiting to install kagan-tools** means a plugin install is running. The name is the folder the plugin came from, or its own name from an index; an address that starts with `git:` says **a plugin**.
- A plugin may add one short piece of plain text, such as a usage figure, with its own label first. It can run a command when the plugin names one. At most four show. Turn **Plugin status** off in Settings → Installed to hide them.

A question, a finished turn, or an update never takes your keyboard. Plugins cannot draw inside the foot.

## Page and header

The page header names the thread in 13 px semibold with its project in muted type, and holds the controls for it:

- **N changed** appears while the thread has changed files and the panels are closed. Click it to open **Changes**.
- **Panels** opens or closes the panel column. It is also Cmd+Alt+B.
- **Stop** (Cmd+.) ends the program.
- The thread menu (Cmd+Shift+M) holds **Pin** or **Unpin**, **Archive**, **Rename…**, **Copy thread ID**, **Move to project**, **Notifications**, **New automation…**, and **Save diagnostics**. A plugin command can join the end.

A plugin can put a command button on the header with `"header": true`, and a command in the thread menu with `"menu": true`.

A page of its own, such as Settings, Archived, Skills, Automations, a plugin page, or a review, draws inside the same lifted page with its own title and **Close**. Nothing draws a second frame around the work.

## Panels

The panels are a 280-point column on the sky at the page's right, level with the page's top and bottom. It has no card and no fill of its own; one hairline runs under its tab row.

The tab row holds **Changes** and **Details** for the shown thread, **Questions** while a question waits, then the open plugin panels, the **Browser**, and each extra **Terminal**, then **Preview** while a file is open. The chosen tab fills with the raised color. A waiting **Questions** tab carries its count in the needs color.

The row draws whole tabs only. When a tab does not fit, **+N** lists every tab in the row's order and one **Open a panel…** row for the Browser, a terminal, and the plugin panels that are not open. **✕** closes the panels.

A question that only you can answer opens the panels over the page. A question in the panels draws no card: the drawer shows its thread, the question, and its options. When that thread's chat is on screen, the question card is drawn in the chat instead, and **Questions** says **Waiting in the chat below**.

### Changes

**Changes** lists the shown thread's changed files. In a git folder, **Uncommitted** is the work not yet committed, and **Branch** is this branch against its base. Click a file, or **Open review**, to open the diff in the page. The review can also show **Last commit**. A folder that is not git says **Not a git folder.**

### Details

**Details** shows the folder, the folder kind, and the program. The copy icon copies the folder path.

In a git folder it also shows the branch, how many commits it is ahead of and behind the base branch, and the last five commits. kagan reads your folder every few seconds. It never fetches and never contacts GitHub. `kg thread details` prints the same facts.

### Questions

**Questions** lists each question that waits, with the thread title. Approvals come before other questions. You can approve a plugin install. Only you can approve a request to delete a thread. An install card selects **Cancel** first, so an accidental Enter does not install.

An approval card says where a command runs, lists the powers it grants, and puts the answer that grants nothing first. A question shows its options, and its answer card takes the keyboard. Tab stays inside it. Escape closes the form without answering, and the question stays in the list.

### Browser

**Open a panel…** lists **Browser** while it is closed. Type an address and press Enter. Only http and https pages open. A local address such as `localhost:3000` opens over http. Your logins end when the page closes. It cannot use your camera or microphone. Closing the tab closes the page. On Linux the page is the system WebKit view. kagan uses an X11 window when `DISPLAY` is set, including XWayland. A Wayland desktop with no X11 display shows one sentence instead of the page.

The address row has **Back**, **Forward**, **Reload**, and a button that opens the address in your usual browser. Back, Forward, and Reload stay off until a page is open. A lock marks an https address.

A thread's agent can drive the same page with `kg browser`. The tab then shows **Driven by** the thread and **Take back page** instead of the address field, and the four buttons stay. Take back page, or `kg browser close`, leaves the page open for you with its address in the field. Showing another thread hides the page without closing it. The Browser tab comes back with that thread. A plugin can drive this same page when you approve the Browser area on its install card. It does not add a second Browser tab. Only one thread drives it. Another thread is refused, and the message names the owner. After 30 minutes with no `kg browser` command, the next command ends that control and leaves the page as yours.

### Extra terminals

Choose **Terminal** in **Open a panel…**, or press Cmd+T, to open a shell in the thread's folder. Each shell is a tab: **Terminal 1**, **Terminal 2**, and so on. The page always shows the program.

Click a tab, or press Shift+Cmd+] and Shift+Cmd+[ (Ctrl+Page Down and Ctrl+Page Up off macOS), to move between the program and the shells. Close a shell with **×**, Cmd+Shift+W, or `exit`.

`kg thread terminal new`, `list`, and `close` do this from a terminal. Add `--terminal <n>` to `kg thread input` and the other terminal commands to select an extra terminal.

Extra terminals do not change the thread's marks. Archive and Quit end them. They do not return after kagan restarts.

### Preview

**Preview** opens one file read-only. The review's **Preview** button, or `kg preview show <path>`, shows a file. Inside a review it previews the file on screen instead. UTF-8 text and Markdown scroll, a CSV or TSV draws as a table, and a PNG or JPEG fits the column. One file at a time: asking for another replaces it. A line wider than the panel fades at its right edge. A thread switch closes it.

## Thread

The page is the selected thread's chat or terminal: scrollback, mouse, copy, and paste in a terminal, and a transcript with a prompt box in a chat.

When the program ends, the line under it says why, in full, and shows **Start again**. Start again picks up a Claude Code or Codex conversation where you left it, when kagan can find it.

### Links

Hold Cmd and click a link in the terminal. On Linux and Windows, hold Ctrl and click it.

When a program prints a local address, **Open localhost:3000** appears over the terminal. Click it, or press Cmd+Alt+O (Ctrl+Shift+K, then O, off macOS). `kg thread links` lists the links from the thread's terminals.

## Command list

Press Cmd+Shift+P, or run `kg window command-list`. The list is one of its own rows, and its footer shows this key.

Type to filter. Each row shows its key. Enter runs the selected command. A command that cannot run now is gray and tells you why.

**Saved prompts** (Cmd+Shift+I) lists stored text the person can send. The field searches the title and the body. Cmd+D stars the selected row and Cmd+Alt+Backspace deletes it (off macOS, press Ctrl+Shift+K and then D or Backspace). Enter sends its body to the shown thread: a terminal gets it typed and submitted, a chat gets it as a prompt. **New saved prompt** (Cmd+Alt+N, or Ctrl+Shift+K then N off macOS) writes one in the same list; Cmd+Alt+S (Ctrl+Shift+K then S off macOS) saves it and Escape drops it. `kg saved-prompt` does the same.

## Settings

Press Cmd+, or click the gear in the list's foot. Settings takes over the page: a section list at the left, and one section at a time at the right.

- **General** holds agent integration, notifications, ask before archiving, and the Agents, Branches, and Terminal rows.
- **Appearance** holds Theme, Mode, Density, UI font, Terminal font, and Terminal text size.
- **Keyboard** lists every shortcut, grouped by where it applies.
- **Installed** holds plugin updates, plugins, indexes, plugin status, and the Sidebar and Review choices.
- **Updates** shows the version, **Check now**, what the last check found, and **Check automatically**, which is off until you turn it on.

Settings → **General** holds **Delete archived threads** and its days: turn it on and set the days, and kagan deletes a thread archived longer than that with its history. A thread in a personal folder stays archived, because deleting it would remove the folder.

Escape or **Close** leaves Settings.

## Quit

Quit ends every program. If a program is running, kagan asks first. Close the window to keep the programs running. `kg window quit` ends them without asking.

On macOS, Quit is Cmd+Q and Close is Cmd+W. Click the Dock icon to open the window again.
