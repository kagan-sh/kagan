# Threads

A thread is one program in one folder, shown as a chat or terminal. The program can be an agent, a shell, or any command. In a git repository, the default folder is a new worktree, leaving the project folder unchanged.

## Start a thread

Click **+** next to a project, or press Cmd+N.

The New thread screen lists Claude Code and Codex even when not installed, other known agents on your `PATH` (and `~/.local/bin/agy`), your login shell, and saved programs as one row of round seals. Type a name or leave it empty to keep the program's name. Click a seal, or Tab to the row and use arrow keys; Enter picks the seal, **Run as** chooses **Terminal** or **Chat** (for ACP-capable agents; see [Agents & usage](agents.md)), and **Start** starts the thread. **Custom command…**, the last program row, types another command.

```bash
kg thread run --project-id <project-id> --program claude
```

`kg project list` shows ids. For Personal, add `--environment personal`.

A program line splits at spaces. Single or double quotes keep spaces together, such as `'/Applications/My Tool/bin/tool' --flag "a b"`. A backslash is a usual character, so Windows paths need no change.

`kg thread paste <id> --file <path>` sends a file up to 1 MiB, or stdin with `-`, without pressing Enter.

`kg thread send <id> <text>` types text and presses Enter, up to 1 MiB. It writes into whatever the program reads, so a busy program or half-typed line still receives it; what Enter does belongs to the program. The thread log gets a user message only after the write succeeds. It fails when the program is not running, the text is empty or only control characters, or the write fails. In a chat thread this is the prompt: while the agent replies, text waits in the queue; `kg thread queue <id>` lists it, `kg thread unqueue <id> <n>` drops it, and `kg thread steer <id> --message <n>` cancels the reply and sends that message next.

## Folders

For a git project, **New worktree** (default) and **Project folder** both let you pick a local branch.

- **New worktree**: a second checkout on a new branch; your project folder does not change. It starts from the picked branch (initially the current branch). kagan does not fetch, and the branch has no upstream.
- **Project folder**: the folder you added. It stays on the current branch unless you check out a local branch or create one from a local branch; the new branch is named after the thread title. Creating or switching waits until you commit or stash, the checkout is not mid-merge, rebase, cherry-pick, or revert, HEAD is on a branch with a commit, and no other unarchived thread uses the folder.
- **Personal folder**: a new folder in the data folder, for Personal only.

A folder without a git commit always runs in the folder itself; the screen says so.

`--environment` selects the folder:

| Value | Folder |
| --- | --- |
| `worktree` (default) | New worktree. Add `:<base>`, or `:<base>:<branch>`, to set start point and branch name |
| `project-default` | Project folder, on the current branch |
| `project-on:checkout:<branch>` | Project folder, after checking out that local branch |
| `project-on:new:<base>` | Project folder, on a new branch created from that local branch |
| `personal` | Personal folder |
| `reuse:<id>` | The folder of an existing environment |

### Setup scripts

A repository can have `.kagan/setup` and `.kagan/teardown`. kagan runs `.kagan/setup` in a new worktree before the program starts, and `.kagan/teardown` before removing the worktree. Neither runs in a project folder or Personal folder.

> [!CAUTION]
> Before starting a thread in a repository you do not trust, click **Show script** and read it. The script can damage your files.

If setup fails, the program does not start; the screen shows the error and **Retry**. Add files the script makes to `.gitignore`.

### Environment variables

Set shared variables in **Settings → General**, or per-project variables on a project's page (`kg env set <KEY> --project <project-id>`). They pass to every program kagan starts in that scope.

## Stop and start again

- **Stop** (Cmd+.) ends the program; `kg thread stop <id>` does the same.
- **Start again** (Cmd+Shift+S) runs the same program in the same thread and folder; `kg thread start-again <id>` does the same.

**Start again** continues:

- Claude Code continues its conversation; if gone, it starts a new one and the thread's events say so.
- Codex continues when the program line is plain `codex` and kagan can identify the conversation: the only one Codex started in that folder since the thread last started.
- If two Codex threads share a folder, or the line has words after `codex`, Codex starts a new conversation and the thread's events say so.
- With agent integration off in Settings, the program starts fresh.

After a restart, a program that was still running starts again when you open its thread or send it text. It continues Claude Code, Codex, OpenCode, Pi, or Kimi Code conversations like Start again. A program you stopped stays stopped.

## When a program ends

The line under the terminal says why. The thread keeps the last screen and scrollback after a restart.

- Exit code 0: the thread is idle.
- Another exit code or a signal: the thread fails and shows that it needs you.
- kagan quit or crashed while the program ran: kagan starts it again without keeping that run's screen. A program already asked to stop stays stopped, and the thread says kagan quit while it was running.

If a very large screen does not fit, the thread keeps less and tells you.

## Archive and delete

**Archive** takes a thread off the list at once and keeps its history. The program stops after 10 seconds, with the row already gone: the stop, agent files, and worktree removal happen after the click. Unarchive within those 10 seconds cancels the stop. Open **Archived** and click **Restore** to bring it back.

When a thread has child threads, the window first asks `Also archives N child threads.`, and Archive takes them too. **Archive** is the default, Escape cancels, and **Don’t ask again** saves the choice; **Ask before archiving** in Settings turns it back on. `kg thread archive` never asks.

**Delete** removes the thread and its history; kagan asks first. In **Archived**, each row has **Restore** and **Delete** (single-thread confirmation), and **Delete all N…** deletes every archived thread at once (showing the full archive count even when filtered), then shrinks the database file. Restoring or archiving another thread while a bulk delete approval waits withdraws and refreshes the approval with the updated count. Settings can also delete archived threads older than a set number of days.

After the last thread of a worktree stays archived for 10 seconds, kagan removes the worktree:

- Files ignored by git go with the folder.
- If git does not ignore some files, kagan keeps the folder and names them. Commit, delete, or ignore them, then click **Retry** (hover for git error details).
- The branch and commits stay. `kg environment restore <thread-id>` makes the folder again.

kagan keeps a Personal folder until you delete its thread and never removes a project folder.

```bash
kg thread archive <id>
kg thread archive --self
kg thread unarchive <id>
kg thread delete <id>
```

`archive`, `stop`, `delete`, `cancel` and `move` need the id you name, or `--self` for the thread running the command; they do not use the environment's thread id.

## Move to another project

A thread can be filed under another project. Press Cmd+Shift+E (`Ctrl+Shift+E` on Windows and Linux), or open the thread's menu → **Move to project**, to open a searchable card of your other projects (naming the current project). Type to filter case-insensitively, Enter moves, Escape closes and restores focus. From a terminal:

```bash
kg thread move <id> --project-id <project>
kg thread move --self --project-id <project>
```

A thread moved into a standard project takes that project's folder when its folder is a non-git Personal folder, or a project checkout where either folder is a git repository: its stored conversation is cleared and a running program is stopped first so the next turn runs there. Every other move changes only the filing: title, transcript, folder, branch, child threads, and a running program stay. The folder still belongs to the project that made it, so archiving the thread removes that worktree in that project. A project cannot be removed while a thread filed elsewhere runs in one of its folders; move the thread back or delete it first.

## Notifications

When a thread needs you off screen, kagan can show a system notification with its title. Settings → General → Notifications picks which events post: **All**, **Only when it asks me**, or **Off**. Or run `kg preference set notify all|asks|off`.

Per thread: open the thread's menu (page header or list row) → **Notifications** → **Default**, **All**, **Only when it asks me**, or **Muted**. Muted threads show a small muted mark beside the title and in the list. `kg thread notify <id> default|all|asks|muted` does the same.

Opening a thread clears its notification. `kg notify test` sends one test notification.

[`kg` command](cli.md) lists thread commands and flags.
