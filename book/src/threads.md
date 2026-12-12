# Threads

A thread is one program in one folder, shown as a chat or a terminal on the page. The program can be an agent, a shell, or any other command. In a git repository the default folder is a new worktree, so the project folder you added does not change.

## Start a thread

Click **+** next to a project, or press Cmd+N.

The New thread screen lists Claude Code and Codex even when they are not installed, other known agents on your `PATH` (and `~/.local/bin/agy`), your login shell, and the programs you saved, as one row of round seals. Type a name, or leave the field empty to keep the program's name. Click a seal, or Tab to the row and use the arrow keys; Enter picks the seal, **Run as** chooses **Terminal** or **Chat** (for ACP-capable agents—see [Agents & usage](agents.md)), and **Start** starts the thread. **Custom command…**, the last row of the program list, types a different command.

```bash
kg thread run --project-id <project-id> --program claude
```

`kg project list` shows the ids. For Personal, add `--environment personal`.

A program line splits at spaces. Single or double quotes keep spaces together, for example `'/Applications/My Tool/bin/tool' --flag "a b"`. A backslash is a usual character, so a Windows path needs no change.

`kg thread paste <id> --file <path>` sends a file, up to 1 MiB. Use `-` for stdin. Paste does not press Enter.

`kg thread send <id> <text>` types that text and presses Enter, up to 1 MiB. It writes into whatever the program is reading, so a busy program or a half-typed line still receives it. What Enter does belongs to that program. The thread log gets a user message only after the write succeeds. It fails when the program is not running, when the text is empty or only control characters, or when the write fails. In a chat thread the same call is the prompt: while the agent is still replying the text waits in the thread's queue instead, `kg thread queue <id>` lists it, `kg thread unqueue <id> <n>` drops it, and `kg thread steer <id> --message <n>` cancels the reply and sends that message next.

## Folders

On the New thread screen, a git project offers **New worktree** and **Project folder**. New worktree is the default. Both let you pick a local branch.

- **New worktree**: a second checkout on a new branch. Your project folder does not change. It starts from the branch you pick, which begins as the current branch. kagan does not fetch, and the new branch has no upstream.
- **Project folder**: the folder you added. It stays on the current branch unless you check out a local branch or create one from a local branch. The new branch’s name is the thread title. Creating or switching waits until you commit or stash, the checkout is not in the middle of a merge, rebase, cherry-pick, or revert, HEAD is on a branch with a commit, and no other unarchived thread is using the folder.
- **Personal folder**: a new folder in the data folder, for Personal only.

A folder without a git commit always runs in the folder itself. The screen tells you.

`--environment` selects the folder:

| Value | Folder |
| --- | --- |
| `worktree` (default) | New worktree. Add `:<base>`, or `:<base>:<branch>`, to set the start point and the branch name |
| `project-default` | Project folder, on the current branch |
| `project-on:checkout:<branch>` | Project folder, after checking out that local branch |
| `project-on:new:<base>` | Project folder, on a new branch created from that local branch |
| `personal` | Personal folder |
| `reuse:<id>` | The folder of an environment that exists |

### Setup scripts

A repository can have `.kagan/setup` and `.kagan/teardown` in git. kagan runs `.kagan/setup` in a new worktree before the program starts, and `.kagan/teardown` before it removes the worktree. These scripts do not run in a project folder or a Personal folder.

> [!CAUTION]
> Before you start a thread in a repository you do not trust, click **Show script** and read it. The script can cause damage to your files.

If setup fails, the program does not start. The screen shows the error and **Retry**. Add the files the script makes to `.gitignore`.

### Environment variables

Set shared variables in **Settings → General**, or per-project variables on a project's page (or via `kg env set <KEY> --project <project-id>`). Variables are passed to every program kagan starts in that scope.

## Stop and start again

- **Stop** (Cmd+.) ends the program. `kg thread stop <id>` does the same.
- **Start again** (Cmd+Shift+S) runs the same program in the same thread and folder. `kg thread start-again <id>` does the same.

What **Start again** continues:

- Claude Code continues its conversation. If that conversation is gone, it starts a new one, and the thread's events say so.
- Codex, when the program line is plain `codex`, continues its conversation when kagan can tell which one it was: the only conversation Codex started in that folder since the thread last started.
- If two Codex threads share a folder, or the line has other words after `codex`, Codex starts a new conversation, and the thread's events say so.
- With agent integration off in Settings, the program starts fresh.

Restarting kagan starts a program again when it was still running, and continues a Claude Code, Codex, Cursor Agent, OpenCode, Pi, or Kimi Code conversation the same way Start again does. A program you stopped stays stopped.

## When a program ends

The line under the terminal says why. The thread keeps the last screen and its scrollback after a restart.

- Exit code 0: the thread is idle.
- Another exit code, or a signal: the thread fails and shows that it needs you.
- kagan quit or crashed while the program was still running: kagan starts it again. The screen from that run is not kept. A program you had already asked to stop stays stopped, and the thread says kagan quit while it was running.

If a very large screen does not fit, the thread keeps less of it and tells you.

## Archive and delete

**Archive** takes a thread off the list at once and keeps its history. The program stops after 10 seconds, and the row is already gone: the stop, the agent's files and a worktree's removal happen after the click. Unarchive in those 10 seconds cancels the stop. Open **Archived** and click **Restore** to bring it back.

When a thread has child threads nested under it, the window asks first with one line, `Also archives N child threads.`, before anything happens, and Archive takes them with it. **Archive** is the default, Escape cancels, and **Don’t ask again** saves the choice; the **Ask before archiving** switch in Settings turns it back on. `kg thread archive` never asks.

**Delete** removes the thread and its history. kagan asks you first. In **Archived**, each row has **Restore** and **Delete** (with single-thread confirmation), and **Delete all N…** deletes every archived thread at once (showing the full archived count even when filtered), then shrinks the database file. If you restore or archive another thread while a bulk delete approval is waiting, kagan withdraws and refreshes the approval with the updated count. Settings can also delete archived threads older than a number of days you set.

After the last thread of a worktree stays archived for 10 seconds, kagan removes the worktree:

- Files that git ignores go with the folder.
- If git does not ignore some files, kagan keeps the folder and names them. Commit, delete, or ignore them, then click **Retry** (hover for the git error details).
- The branch and its commits stay. `kg environment restore <thread-id>` makes the folder again.

kagan keeps a Personal folder until you delete its thread. kagan never removes a project folder.

```bash
kg thread archive <id>
kg thread archive --self
kg thread unarchive <id>
kg thread delete <id>
```

`archive`, `stop`, `delete`, `cancel` and `move` need the id you name, or `--self` to act on the thread that runs the command; the environment's thread id is not used by them.

## Move to another project

A thread can be filed under another project without leaving its folder. Press Cmd+Shift+E (`Ctrl+Shift+E` on Windows and Linux), or open the thread's menu and choose **Move to project**, to open a searchable card listing your other projects (naming the current project). Type to filter case-insensitively, press Enter to move, or press Escape to close and restore focus. From a terminal, run:

```bash
kg thread move <id> --project-id <project>
kg thread move --self --project-id <project>
```

Only the filing changes: the title, transcript, folder, branch, child threads and a running program stay as they are. The folder still belongs to the project that made it, so archiving the thread removes that worktree in that project. A project cannot be removed while a thread filed elsewhere still runs in one of its folders; move the thread back or delete it first.

## Notifications

When a thread needs you and is not on screen, kagan can show a system notification with the thread title. Settings → General → Notifications picks which events post: **All**, **Only when it asks me**, or **Off**. Or run `kg preference set notify all|asks|off`.

One thread can differ. Open the thread's menu (the page header or the list row), choose **Notifications**, then **Default**, **All**, **Only when it asks me**, or **Muted**. Muted threads show a small muted mark beside the title and in the list. `kg thread notify <id> default|all|asks|muted` does the same.

Opening a thread clears its notification. `kg notify test` sends one test notification.

[`kg` command](cli.md) lists the thread commands and their flags.
