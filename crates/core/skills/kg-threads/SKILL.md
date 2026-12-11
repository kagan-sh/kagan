---
name: kg-threads
description: "Create or operate a kagan thread. Use this when you would spawn a subagent, use Task or Agent, or delegate work. Says when work stays here, and how to start, paste, wait, stop, ask, and read a thread."
---

# Threads

`kg status --json` gives this thread, its project, environment, warnings, and `cli` (the binary talking to the open app); `kg usage show` checks provider usage limits. `KG_THREAD_ID`, `KG_PROJECT_ID`, and `KG_ENVIRONMENT_ID` fill matching arguments, except `archive`, `stop`, `delete`, `cancel`, and `move` require an explicit id or `--self`. Use `kg thread <command> --help` for live flags and `kg guide threads` for state definitions (`waiting`, `idle`, `busy`). Pass `--json` when output drives the next command.

## When to stay here vs start a child

Keep single-track work, interactive tasks with the person, or commands in this folder in this thread—avoiding extra coordination and context-splitting overhead. Start a child thread when parallel execution, an isolated worktree, or a separate context window genuinely helps, and use `kg thread run` rather than `Task`, `Agent`, or a built-in subagent tool because the person sees and can stop every kagan thread.

`kg thread ask <id> <title> --option <id=label> --option <id=label>` asks the person a question and waits for their answer (`--describe` adds a line under an option; pass `$KG_THREAD_ID` as `<id>` in a thread). It returns the chosen option's text, what they typed under Other, or `cancelled`.

## Start one

```sh
kg thread run --project-id <id> --program <command> --environment <spec> --title <title>
```

- `--program` is the command (`sh`, `claude`, `codex`, `opencode`, etc.; quotes keep spaces together). `kg program list --json` lists installed programs and the default. Model flags belong in `--program` (e.g. `'claude --model <name>'`).
- A chat thread (`--link acp`) takes the agent's own options before its first message: `--option model=<value> --option effort=<value>`. An invalid value fails the run and lists accepted values; `kg thread option <id> <option> <value>` changes one later (setting an option after the first send races that message).
- `--environment` chooses the folder:
  - `reuse:$KG_ENVIRONMENT_ID` shares this thread's folder.
  - `project-default` uses the project's folder; `personal` creates a fresh personal folder.
  - `worktree` (default when omitted) creates a new git worktree from the local branch kagan names (refused if not a git repo; kagan never fetches, so fetch in the project checkout first if needed).
  - Other specs are in `kg guide environments`.
- `--title` names the thread (defaults to the program). The program may rename it once with `kg thread rename`; a name set in the window stays.
- `--parent-thread-id $KG_THREAD_ID` nests the child under this thread and delivers its results here. `--lifecycle-owner-thread-id` ties its lifetime to the owner. `--visibility hidden` keeps it out of the sidebar while remaining reachable by id.

## Move it to another project

`kg thread move <id> --project-id <project>` (or `--self`) refiles the thread under another project while keeping its title, history, folder, branch, children, and running program unchanged. Refused if already there or the project is missing.

## A chat thread

A thread with `--link acp` draws a chat instead of a terminal: its transcript is its events and `send` is the prompt. `--link acp` accepts `claude`, `codex`, `agy`, `kimi`, or `opencode`. A terminal thread has no chat, and `screen`, `resize`, and `paste` are refused for a chat. A plugin with the `chat` area reads the same transcript with `kagan/chat`.

## Send the task

`kg thread run` does not take the prompt:

- `kg thread send <id> <text>` types text and presses Enter (up to 1 MiB) and writes a user message. While an agent is replying, the message queues and the command reports that it queued.
- `kg thread paste <id> --file <path>` sends text to a terminal without pressing Enter (`-` reads stdin). Use `--file` for long prompts or backticks in a terminal thread so the shell does not expand `$(...)` before `kg` sees it.

## Read it back

A chat parent hears every child automatically without polling: kagan sends a `[kagan]` message into this conversation when a child's turn ends, asks, fails, or exits, with its title, id, and last replies (`kg thread events <id> --kind message --limit 20 --order desc`). Children ending within two seconds arrive together; a terminal parent is typed a line instead. A stop or cancel requested by the person sends nothing, and `--quiet` on `kg thread run` disables these messages for that child. Follow the summary rather than dumping the child's full tool output into this context; use `--after-seq` to page when needed.

- `kg thread events <id> --json` reads the transcript (200 events per page, oldest first, 1000 max; `--order desc --limit 200` for newest, `--before-seq <seq> --order desc` to page up, `--all` for the full log, `--kind <type>` to filter).
- `kg thread wait <id> --timeout-ms <ms>` blocks when you must wait on one child and returns `waiting`, `exited`, `failed`, `not-busy`, or `timeout`.
- `kg thread wait-event <id> --kind <kind> --timeout-ms <ms>` blocks on one event.
- `kg thread screen <id> --scrollback` prints a terminal thread's kept text (read after the turn ends so output is settled).

## Queue, steer, stop, and archive

- `kg thread queue <id>` lists waiting messages; `kg thread unqueue <id> <n>` drops one; `kg thread edit-queued` edits one. An empty queue means messages were already sent (see `events`).
- `kg thread steer <id> <text>` (or `--message <n>`) cancels the running reply and sends this next.
- `kg thread cancel <id>` interrupts the reply and keeps the agent. `kg thread stop <id>` ends the agent. Neither archives the thread; both take an explicit id or `--self`.
- `kg thread get <id> --json` returns the row (`status` stays `idle` when archived, so check `archivedAt` before treating a thread as live).
- `kg thread list --archived true --json` lists archived rows (`false` for live only; omit for both).
- `kg thread archive <id>` (or `--self`) retires a thread after a short undo grace once its work is finished, keeping its history; `unarchive` restores it.
- `kg thread start-again <id>` restarts a stopped program in the same folder when the person asks to resume it.

## Approvals

Only the person approves plugin powers, `kg thread delete` (naming any personal folder it would remove), and `kg thread ask` questions in the app; do not answer approvals or approve powers on their behalf. A chat plugin draws; the host handles input and approvals. Stop, archive, and unarchive do not ask.
