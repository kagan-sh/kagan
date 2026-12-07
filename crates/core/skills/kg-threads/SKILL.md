---
name: kg-threads
description: "Create or operate a kagan thread. Use this when you would spawn a subagent, use Task or Agent, or delegate work. Says when work stays here, and how to start, paste, wait, stop, ask, and read a thread."
---

# Threads

`kg status --json` is this thread, and `cli` in it is the binary that talks to the open app. `KG_THREAD_ID`, `KG_PROJECT_ID` and `KG_ENVIRONMENT_ID` fill the matching arguments, except for `archive`, `stop`, `delete`, `cancel` and `move`: those need the id you name, or `--self` for the thread that runs the command. `kg thread <command> --help` has the live flags; `kg guide threads` has the flag list and what `waiting`, `idle` and `busy` mean. Pass `--json` when the output decides the next command. A nonzero exit is a failure, and its error often names the command to run instead.

A helper, reviewer, or parallel worker is another kagan thread. Task, Agent, and this program's subagent tool are the wrong tool. One task stays in this thread.

## When the job stays here

Keep the work here when it is one task, the person is talking to you, or you are running a command in this folder. Do not start a thread to hold a note, to retry the same edit, or to ask something you can ask here.

`kg thread ask <id> <title> --option <id=label> --option <id=label>` asks the person a question and waits for their answer; it needs both positionals, so in a thread pass `$KG_THREAD_ID` as `<id>`, and `--describe` adds a line under an option. It returns the chosen option's text, what they typed under Other, or `cancelled`.

## Start one

```sh
kg thread run --project-id <id> --program <command> --environment <spec> --title <title>
```

- `--program` is the command, such as `sh`, `claude`, `codex` or `opencode`. Words split on spaces; single or double quotes keep spaces together. `kg program list --json` lists what is installed and the default.
- kagan does not take a model. A model flag belongs to the program: `--program 'claude --model <name>'`.
- A chat thread (`--link acp`) takes the agent's own options before its first message: `--option model=<value> --option effort=<value>`, repeated for each. A value the agent does not offer fails the run and lists every value it does; read that error and retry with one of them, rather than hunting for the list. `kg thread option <id> <option> <value>` changes one later. Setting an option after the first send races that message.
- `--environment` chooses the folder:
  - `reuse:$KG_ENVIRONMENT_ID` is this thread's folder, and the answer to "in the same folder as you".
  - `project-default` is the project's own folder; `personal` is a fresh personal folder.
  - `worktree` is a new worktree and the default when the flag is omitted. It is refused when the project's folder is not a git repository, so use `project-default` or `reuse:` there. A worktree starts from the local branch kagan names, and kagan never fetches: fetch in the project checkout first when the child must see a fresh branch.
  - Other forms are in `kg guide environments`.
- `--title` is the thread's name. Omit it and the title starts as the program. The program may rename the thread once with `kg thread rename`; a name set in the window stays.
- `--parent-thread-id $KG_THREAD_ID` nests the new thread under this one and reports what it does here. `--lifecycle-owner-thread-id` makes it live and die with the owner. `--visibility hidden` keeps it out of the sidebar; it stays reachable by id.

The rest are `kg thread run --help`.

## Move it to another project

`kg thread move <id> --project-id <project>` files the thread under another project; `--self` files the thread that runs the command. Only the filing changes: the title, history, folder, branch, children and any running program stay as they were, and the environment keeps the project that made it. Use it when the work belongs to another project but should continue in this folder. The move is refused when the thread is already there or the project is missing, and an id from `KG_THREAD_ID` alone never names a thread: pass the id, or `--self`.

## A chat thread

A thread whose link is `acp` draws a chat instead of a terminal: its transcript is its events and `send` is the prompt. `--link acp` takes `claude`, `codex`, `gemini`, `kimi` or `opencode`, and kagan runs that agent's own ACP command; any other program is refused. A terminal thread has no chat, and `screen`, `resize` and `paste` are refused for a chat. A plugin with the `chat` area reads the same transcript with `kagan/chat`.

## Send the task

`kg thread run` does not take the prompt.

- `kg thread send <id> <text>` types the text and presses Enter, up to 1 MiB, and writes a user message. On a chat thread it is the prompt. While the agent replies it waits in the thread's queue and the reply says so; that is not a failure, so do not resend it.
- `kg thread paste <id> --file <path>` sends text to a terminal without pressing Enter, and `-` reads stdin. A chat thread has no terminal, so paste is refused there.
- A terminal thread takes a long prompt, or one with backticks, from a file: `kg thread paste --file`; inside double quotes the shell runs `$(...)` before `kg` sees the text.

## Read it back

- `kg thread events <id> --json` is the transcript: messages, each tool call with its command and output, `turn.ended` with its outcome, and waiting states. It reads one page of 200 events, oldest first, and 1000 at most; `--order desc --limit 200` reads the newest page, `--before-seq <seq> --order desc` the page above it, `--all` the whole log, and `--kind <type>` narrows a page to one type, such as `message` for the replies alone.
- `kg thread wait <id> --timeout-ms <ms>` blocks until a reply ends, the program ends, or the time is up, and returns `waiting`, `exited`, `failed`, `not-busy` or `timeout`.
- `kg thread wait-event <id> --kind <kind> --timeout-ms <ms>` blocks on one event.
- `kg thread screen <id> --scrollback` is a terminal thread's kept text. Read it after the turn ends: `send` then reading at once races the output.
- Do not poll with sleeps or repeated status reads.

A parent hears every child without polling: kagan sends one short `[kagan]` message into this conversation when a child's turn ends, it asks, it fails with the agent's error, or its program exits, with the child's title, its id and the child's last replies (`kg thread events <id> --kind message --limit 20 --order desc`); children that end within two seconds come as one message. Follow that read, not the whole log: a child's tool output is what floods this context, and `--after-seq` pages back for anything else. A terminal parent is typed a line instead. A stop or cancel the person asked for sends nothing, and `--quiet` on `kg thread run` turns it off for that child. `kg thread wait` is still there when this thread has to block on one child.

## While it replies, stop, and read the row

- `kg thread queue <id>` lists what waits; `kg thread unqueue <id> <n>` drops one by its number; `kg thread edit-queued` changes its text. A queue that is empty has already sent its messages: read them in `events`.
- `kg thread steer <id> <text>`, or `--message <n>`, cancels the running reply and sends this next. Use it when the plan is wrong; a plain send waits its turn.
- `kg thread cancel <id>` interrupts the reply and keeps the agent. `kg thread stop <id>` ends the agent now. Stop is not archive, and cancel is not archive either. Both take the id you name; `--self` is this thread.
- `kg thread get <id> --json` is the row. `status` is the run state, so an archived thread still reads `idle`: check `archivedAt` before treating one as live.
- `kg thread list --archived true --json` lists only archived rows; `--archived false` lists only live ones, and leaving it out lists both.
- `kg thread archive <id>` retires the thread after a short undo grace and keeps its history; `unarchive` brings it back. Archive only the id you were given, and only once its work is done; `kg thread archive --self` retires this thread.
- `kg thread start-again <id>` runs a stopped program again in the same folder. Only the person asking for that runs it.

## The person approves

- Plugin install, and a reload whose powers grew, wait for the person; the command fails if they decline.
- `kg thread delete` waits for the person, and the question names a personal folder when delete would remove one.
- A question from `kg thread ask` is theirs to answer.

Never answer an approval and never approve powers for them. A chat plugin draws; the host types and answers. Stop, archive and unarchive do not ask.
