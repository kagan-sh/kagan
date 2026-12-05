---
name: kg-threads
description: "Create or operate a kagan thread. Use this when you would spawn a subagent, use Task or Agent, or delegate work. Says when work stays here, and how to start, paste, wait, stop, ask, and read a thread."
---

# Threads

`kg` is how you use kagan. `kg status --json` is this thread. `KG_THREAD_ID`, `KG_PROJECT_ID`, and `KG_ENVIRONMENT_ID` fill the matching arguments when you leave them out. `cli` in that status is the binary that talks to the open app.

Read `kg guide threads` for the flag list and for what `waiting`, `idle`, and `busy` mean. Read `kg thread <command> --help` for the live flags. This skill says when a job is another thread, and the commands that do it. Pass `--json` when the output decides the next command. A nonzero exit is a failure.

A helper, reviewer, or parallel worker is a kagan thread. Task, Agent, and this program's subagent tool are the wrong tool. One task stays in this thread.

## When the job stays here

Keep the work here when it is one task, the person is talking to you, or you are running a command in this folder. Do not start a thread to hold a note, to retry the same edit, or to ask something you can ask here.

`kg thread ask` raises a question in this thread. The answer arrives as `answered`.

## When it becomes another thread

Start another thread when the work is a separate helper, reviewer, or parallel worker, or when the person asked for one. A thread is one program in one folder. The child does not inherit this conversation. Give it a prompt that names the outcome, the constraints, what to check, and what to report back.

A parent is told about every child without polling: `kg thread inbox` returns what its children recorded since it last read — a finished turn, a question, a failure with the agent's error, or an exit — and `--wait-ms` blocks for the first one, so one call covers all of them. The same child also gets a line typed into a terminal parent's program; a chat parent has no terminal, so its inbox is how it hears. A stop or cancel the person asked for records nothing. Pass `--quiet` to `kg thread run` to turn both off for that child. `kg thread wait` is still there when this thread has to block until one child's reply ends.

Report the new thread id. Do not build a URL for it.

## A chat thread

A thread whose link is `acp` (started with `--link acp`, or by the window's own agent picker) draws a chat instead of a terminal: its transcript is its events, and the prompt box is the way in. `--link acp` takes `claude`, `codex`, `gemini`, `kimi` or `opencode`, and kagan runs that agent's ACP command itself; any other program is refused. `kg thread events <id>` reads what the agent said; a terminal thread has no chat and `screen`, `resize` and `paste` are refused for one. A plugin with the `chat` area reads the same transcript with `kagan/chat`, and the person may let a plugin draw it. Tell the person `kg thread run --link acp`, not `screen`.

| want | use |
|---|---|
| read the reply | `kg thread events <id>`, with `--after-seq` for what is new |
| send a prompt | `kg thread send <id> <text>`, or `kg thread input <id> <text>` |
| see what waits while the agent replies | `kg thread queue <id>` |
| send a waiting message next | `kg thread steer <id> --message <n>`, or `kg thread steer <id> <text>` |
| drop a waiting message | `kg thread unqueue <id> <n>` |
| interrupt the reply, keep the agent | `kg thread cancel <id>` |
| end the agent | `kg thread stop <id>` |
| hear what my children did | `kg thread inbox --wait-ms <ms>` |

## Start one

```sh
kg thread run --project-id <id> --program <command> --environment <spec> --title <title>
```

- `--project-id` is required. Pass it. Inside a thread, `KG_PROJECT_ID` supplies this project when you mean this project.
- `--program` is the command, such as `claude`, `codex`, `cursor-agent`, `opencode`, `pi`, or `kimi`. `kg program list --json` lists what is installed and the default. Words split on spaces. Single or double quotes keep spaces together. A backslash is an ordinary character.
- kagan does not take a model. A model flag belongs to the program, inside `--program`: `--program 'claude --model <name>'`.
- A chat thread (`--link acp`) takes the agent's own options before its first message: `--option model=<value> --option effort=<value>`, repeatable. `kg thread run` returns only after the agent has accepted each one; a value the agent does not offer fails the run and names what it offers. Option ids are the agent's: `kg thread run` then `kg thread get`/`kg thread events` show them, and `kg thread option` changes one later. A terminal thread rejects `--option`: put the flag in `--program`.
- `--environment` chooses the folder. `project-default` is the project's folder as it is now. `worktree` is a new worktree, and it is the default when you omit the flag. In a folder that is not a git repository, `worktree` is refused: use `project-default`. Other forms (checkout, new branch, personal, reuse) are in `kg guide environments`.
- `--title` is the thread's name. Omit it and the title starts as the program. The program may rename the thread once, with `kg thread rename`. A later rename says the title was kept. A name set in the window stays.

The rest of the flags are `kg thread run --help` and `kg guide threads`.

## A long prompt

`kg thread run` does not take the prompt. The program starts in its terminal. Send the prompt from a file so the shell does not eat it:

```sh
kg thread paste <id> --file <path>
```

`--file -` reads stdin. The cap is 1 MiB. Inside double quotes the shell runs backticks and `$(...)` before `kg` sees the text, which corrupts the prompt and can run commands. Paste sends the file's text and does not add a key after it. A newline in the file reaches the program. Tab and newline stay. Other control characters are dropped.

`kg thread send <id> <text>` types that text and presses Enter. The cap is 1 MiB. The same control characters are dropped. It writes a `message` event with role `user`. It fails when the program is not running. On a chat thread it is the prompt: the same call writes the message and opens the turn, and while a turn runs it waits in that thread's queue instead; the reply names its number and how many messages wait, and names the `kg thread steer` call that sends it now, so check it before assuming the message was delivered. The queue is kept, so a message still waiting after kagan closes waits after the next open, and it sends once, in order, when the agent is running again. `kg thread queue <id>` lists what waits, `kg thread unqueue <id> <n>` drops one, and `kg thread steer <id> --message <n>` cancels the running reply and sends that message next, because ACP cannot add to a turn that already runs.

`kg thread input <id> <text>` types into the terminal, including a short submit. Use paste for anything long.

## Parent and lifetime

`--parent-thread-id <id>` nests the new thread under that thread in the sidebar. It changes nothing about how long the child lives. From this thread, pass `KG_THREAD_ID`. The parent has to be unarchived and in the same project.

`--lifecycle-owner-thread-id <id>` is the thread the new one lives and dies with. Archiving or deleting the owner does the same to the child. Set it only when you create the thread. Stop does not follow the owner. Archive keeps history. Delete removes the thread and its history, and waits for the person. The owner has the same limits as a parent: unarchived, and in this project. The parent and the owner can be different threads.

`--visibility hidden` keeps the thread out of the sidebar. It stays reachable by id. The default is `visible`.

## Paste, wait, stop, ask, and events

Do not poll with sleeps or repeated status reads.

- `kg thread paste <id> --file <path>` sends text, as above.
- `kg thread send <id> <text>` types that text and presses Enter, and writes a user message. On a chat thread a send while the agent replies waits in the thread's queue and says so, with the queue's length: `kg thread queue <id>` lists it, `kg thread unqueue <id> <n>` drops it, and `kg thread steer <id>` sends it first by cancelling the reply.
- `kg thread wait <id> --timeout-ms <ms>` waits until a reply ends, the program ends, or the time is up. `--timeout-ms` is required. It returns `waiting`, `exited` (the row is idle, including after Stop), `failed`, `not-busy`, or `timeout`.
- `kg thread wait-event <id> --kind <kind> --timeout-ms <ms>` waits for one event. `--after-seq` skips what you have already read.
- `kg thread inbox [id] --wait-ms <ms>` is how a parent hears its children: it returns and clears each `done`, `asked`, `failed` (with the agent's error) and `exited` outcome, and `--wait-ms` blocks until the first one lands, then collects for two quiet seconds so children that finish together come in one batch. Use it instead of a sleep loop. A terminal parent also gets a typed line; a chat parent does not, so its inbox is the only way it hears. `--json` gives `{"outcomes":[…]}`.
- `kg thread stop <id>` stops the program now. `kg thread archive <id>` is not a stop. Archive retires the thread after a short undo grace. `kg thread unarchive` brings it back.
- `kg thread ask <id> <title> --option <id=label> --option <id=label>` raises a question. Pass at least two options. The question shows in Questions, with approvals first. The answer arrives as an `answered` event.
- `kg thread get <id>` is the row: status, parent, environment, title. `kg thread events <id> --json` is the log. `--after-seq` and `--limit` page it. `kg thread screen <id> --scrollback` is the kept terminal text.

`kg thread start-again <id>` runs a stopped program again in the same folder. Only the person asking for that runs it. A `claude`, `cursor-agent`, `agent`, `opencode`, `pi` or `kimi` thread, and a plain `codex` thread, resumes its conversation when kagan can find it. A chat thread asks its agent to load the conversation it stored, when the agent says it can load one. When it cannot, the thread says the program started a new one.

## What the person approves

Never answer an approval; never approve powers; a chat plugin draws, the host types and answers.

- Plugin install, and a reload whose powers grew, wait for the person. The command fails if they decline.
- `kg thread delete` waits for the person. The question names a personal folder when delete would remove one.
- A question from `kg thread ask` is theirs to answer.

Stop, archive, and unarchive do not ask.
