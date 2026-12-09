# The window

From left to right: the **left sidebar** (projects and threads), the **center** (the selected thread's terminal), and the **right sidebar**. The right sidebar has Questions, Changes, Details, plugin panels, the Browser, extra terminals, and Preview while a file is open. Open the Browser, a terminal, or a plugin panel with `+`.

The panels toggle sits in the page header's last place on every page while the right sidebar is closed, and at the right sidebar's own top-right corner while it is open, so one control opens and closes it.

On a narrow window, the right sidebar narrows, then hides, then the left one hides. Cmd+B shows the left sidebar. Cmd+Backslash shows the right. Escape closes the one that is open.

## Use the window

1. Start or select a thread in the left sidebar. The center is that thread's terminal. Type to the program there.
2. Open **Changes** in the right sidebar when you want the diff. [Review changes](review.md) sends comments back to the program.
3. Use **Plugins** at the foot of the list for plugin tools and pages, and **kagan** there for Usage, Skills, Automations, **Manage plugins**, and Settings.

The rest of this page is each part of that window.

## Left sidebar

- **+** next to a project starts a thread.
- **Add project** at the bottom adds a folder.
- Right-click a project and choose **Remove project…**. Stop its programs first.

kagan forgets a removed project and its threads. Your folder stays. You cannot remove Personal.

| Mark | Meaning |
| --- | --- |
| Spinner | The program is busy |
| Circle with ! | The thread needs you |
| Octagon with × | The thread failed |
| Check | The program finished while you looked at a different thread |
| Small dot | The program runs and waits |
| Dash | The program ended |
| Pin | You pinned the thread |

**Archived** at the bottom lists archived threads. **Restore** brings one back. Its program stays stopped. **Delete archived…** deletes every archived thread and its history after one question that names them, how much history goes, and any personal folder it would destroy; while it runs the page says **Freeing space…**, and it shrinks the database file when there is room for it.

## The foot

The list closes under one hairline with two named doors on one 32-point line: **kagan** at the left and **Plugins** at the right, with the number of plugin doors after it when there are any. The line is the same height at every plugin count and every list width.

**kagan** opens Usage, Skills, Automations, **Manage plugins…**, and **Settings…**, each with its key.

**Plugins** opens the shelf above the foot: one row for each plugin tool and page, with the plugin's mark (or the first letter of its name) and **Tool** or **Page**. Eight rows show, then the shelf scrolls, and **Manage plugins…** stays at its foot. A plugin with no doors has **No plugins yet.** The shelf stays inside the window, however short it is.

Open a row to open its tool below the threads or its page in the center. A tool opens again on its row, or **Close** returns. **New plugin…**, in the header of **Settings → Installed** and in the command list, opens the new-thread screen with an ask, **What should the plugin do?**, where you pick the agent, Terminal or Chat, and the project; **Build plugin** starts a thread whose first message asks the agent to load the `kg-plugin-authoring` skill. Every door also has an **Open…** row in the command list.

To take a plugin's doors off the shelf, right-click its row and choose **Hide from shelf**, or press Shift+F10 (or the Menu key) on the row the keyboard is on, then Enter. The plugin keeps working, and its tool and pages still open from menus, `kg` and the command palette. **Settings → Installed** lists hidden doors with **Show** to bring them back. The two doors, and kagan's own rooms, stay.

## Activity strip

The strip lives at the foot of the thread list. It is quiet at rest: no line above the list's hairline.

- **1 working** means one thread's program is busy with a reply; **2 working** means two. Click the line, or press Shift+Cmd+Y, to open the log.
- **2 needs you** is the banner at the top of the list: other threads want you. Click it, or press Shift+Cmd+J, to open the next one, and Shift+Cmd+K for the previous one. Both cycle through every thread that needs you, the one you are viewing included; the count leaves out the thread you are viewing.
- **Update available** means a check found a newer kagan. **Not now** in the Update menu hides it here too.
- **Waiting to install kagan-tools** means a plugin install is running. The name is the plugin's folder, never a raw path.

Press the working line, or press Shift+Cmd+Y, to open a card above the foot with what happened, newest first: a mark, the thread, what it did, and how long ago. A row says **Finished**, **Stopped**, **Needs you**, **Failed: exit 1** or **Installed** with the plugin's name; a turn starting is never a row. Eight rows show, then the card scrolls. Press Enter on a row to open that thread, **Clear** to empty the list, and Escape, or the key again, to close it and give the keyboard back where it was. The card shows only while a program works, because the working line is its door.

A plugin may add one short piece of plain text after the working line, such as a usage figure. It shows the plugin's own label first, then the text, in a color for quiet, busy, needs you, or failed. You cannot click these, unless the plugin names a command for the line; then the line is a button that runs it. Hovering shows the plugin's tooltip when it sets one. At most four show, and only while the window is at least 720 px wide. Turn **Plugin status** off in Settings → Installed → Activity to hide them all, or turn one plugin off in Installed.

The list stays in memory and is gone when kagan quits. A question or a finished turn never takes your keyboard. Plugins cannot draw panels in the strip.

## Thread

The center is the selected thread's terminal: scrollback, mouse, copy, and paste.

The header menu has **Pin**, **Archive**, **Rename…**, **Copy thread ID**, and **Save diagnostics**. A plugin can put a command button on that title bar with `"header": true`. When the program ends, the line under the terminal says why, in full, and shows **Start again**; the `…` beside it holds **Save diagnostics** after a failure. Start again picks up a Claude Code or Codex conversation where you left it, when kagan can find it.

A program can rename its thread once. A title you set stays.

### Extra terminals

Click **+** in the right sidebar and choose **Terminal**, or press Cmd+T, to open a shell in the thread's folder. Each shell is a tab: **Terminal 1**, **Terminal 2**, and so on. The center always shows the program.

Click a tab, or press Shift+Cmd+] and Shift+Cmd+[ (Ctrl+Page Down and Ctrl+Page Up off macOS), to move between the program and the shells. Close a shell with **×**, Cmd+Shift+W, or `exit`.

`kg thread terminal new`, `list`, and `close` do this from a terminal. Add `--terminal <n>` to `kg thread input` and the other terminal commands to select an extra terminal.

Extra terminals do not change the thread's marks. Archive and Quit end them. They do not return after kagan restarts.

### Links

Hold Cmd and click a link in the terminal. On Linux and Windows, hold Ctrl and click it.

When a program prints a local address, **Open localhost:3000** appears over the terminal. Click it, or press Cmd+Alt+O (Ctrl+Shift+K, then O, off macOS). `kg thread links` lists the links from the thread's terminals.

### Browser

Click **+** and choose **Browser**. Type an address and press Enter. Only http and https pages open. A local address such as `localhost:3000` opens over http. Your logins end when the page closes. It cannot use your camera or microphone. Closing the tab closes the page. On Linux the page is the system WebKit view. kagan uses an X11 window when `DISPLAY` is set, including XWayland. A Wayland desktop with no X11 display shows one sentence instead of the page.

The address row has **Back**, **Forward**, **Reload**, and a button that opens the address in your usual browser. Back, Forward, and Reload stay off until a page is open. A lock marks an https address.

A thread's agent can drive the same page with `kg browser`. The tab then shows **Driven by** the thread and **Take back page** instead of the address field, and the four buttons stay. Take back page, or `kg browser close`, leaves the page open for you with its address in the field. Showing another thread hides the page without closing it. The Browser tab comes back with that thread. A plugin can drive this same page when you approve the Browser area on its install card. It does not add a second Browser tab. Only one thread drives it. Another thread is refused, and the message names the owner. After 30 minutes with no `kg browser` command, the next command ends that control and leaves the page as yours.

## Details

**Details** shows the folder, the folder kind, and the program. The copy icon copies the folder path.

In a git folder it also shows the branch, how many commits it is ahead of and behind the base branch, and the last five commits. kagan reads your folder every few seconds. It never fetches and never contacts GitHub. `kg thread details` prints the same facts.

## Questions

**Questions** lists each question that waits, with the thread title. Approvals come before other questions. You can approve a plugin install. Only you can approve a request to delete a thread. An install card selects **Cancel** first, so an accidental Enter does not install.

A question that includes fields opens over that thread's terminal and takes the keyboard. Tab stays inside it. Escape closes the form without answering, and the question stays in this list. The form is not drawn over a review, a plugin page, Archived, or Settings, or when the right sidebar is full screen.

If the right sidebar is hidden, its toggle shows how many questions are waiting. A question that only you can answer opens the sidebar over the center.

## Command list

Press Cmd+Shift+P, click the search icon at the top of the list, or run `kg window command-list`. The list is one of its own rows, and its footer shows this key.

Type to filter. Each row shows its key. Enter runs the selected command. A command that cannot run now is gray and tells you why.

**Search threads…** (Cmd+Shift+F) finds threads by title and terminal text. Enter opens the thread at the matching line. After an archived thread's 10 seconds end, search finds it only by title. `kg thread search` gives the same results.

**Saved prompts** (Cmd+Shift+I) lists stored text the person can send. The field searches the title and the body. Cmd+D stars the selected row and Cmd+Alt+Backspace deletes it (off macOS, press Ctrl+Shift+K and then D or Backspace). Enter sends its body to the shown thread: a terminal gets it typed and submitted, a chat gets it as a prompt. **New saved prompt** (Cmd+Alt+N, or Ctrl+Shift+K then N off macOS) writes one in the same list; Cmd+Alt+S (Ctrl+Shift+K then S off macOS) saves it and Escape drops it. `kg saved-prompt` does the same.

## Settings

Press Cmd+, or open **kagan** at the foot's left and choose **Settings…**. Settings has Appearance, Agents, Updates, Keyboard, and Plugins. **Archived** holds **Delete archived threads after 30 days**: turn it on and set the days, and kagan deletes a thread archived longer than that with its history. A thread in a personal folder stays archived, because deleting it would remove the folder. Updates shows the version, **Check now**, what the last check found, and **Check automatically**, which is off until you turn it on. Escape or **Close** leaves Settings.

## Quit

Quit ends every program. If a program is running, kagan asks first. Close the window to keep the programs running. `kg window quit` ends them without asking.

On macOS, Quit is Cmd+Q and Close is Cmd+W. Click the Dock icon to open the window again.
