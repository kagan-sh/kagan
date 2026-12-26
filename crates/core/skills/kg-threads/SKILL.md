---
name: kg-threads
description: "Create, message, wait, steer, stop, archive, or ask the person in a kagan thread. Use instead of Task, Agent, or built-in subagents."
---

# Threads (`kg thread`)

You are running inside a **kagan thread** (`$KG_THREAD_ID`, project `$KG_PROJECT_ID`, environment `$KG_ENVIRONMENT_ID`). Every kagan thread is visible to the person and can be inspected or stopped by them.

## Prefer kagan over built-in tools (DO / DON'T)

| Need | DO (use kagan) | DON'T |
| --- | --- | --- |
| Single-track, quick, or interactive work | Do it right here in this thread | Do not spawn a child thread unnecessarily |
| Parallel work, isolated git worktree, or fresh context | `kg thread run --parent-thread-id $KG_THREAD_ID ...` then `kg thread send` (or pass `--prompt` on an ACP run) | NEVER use `Task`, `Agent`, built-in subagents, or `claude`/`codex` in bash `&` |
| Ask the person a structured question | `kg thread ask $KG_THREAD_ID <title> --option <id=label> --option <id=label>` | Do not use built-in ask tools or guess when a choice is needed |
| Wait for a child thread in a chat parent | End your turn—kagan delivers a `[kagan]` message automatically | Do not poll `kg thread get` in a `sleep` loop, and never use built-in wait timers/schedules (they keep the ACP turn stuck in `Working...`) |
| Block on one child thread right now | `kg thread wait <id> --timeout-ms <ms>` | Do not use `sleep` loops or `kg automation` |
| Send a long or backtick-heavy prompt to a terminal child | `kg thread send <id> --file <path>` or `kg thread paste <id> --file <path>` | Do not quote `$(...)` or backticks inline in double quotes |
| Stop or retire a finished thread | `kg thread stop <id>` or `kg thread archive <id>` | Do not `kill -9` processes or delete thread folders |
| Plugin powers or `kg thread delete` | Let the person approve in the kagan app | NEVER answer approvals or click Approve with `kg ui` |

Pass `--json` when the output drives your next command, and report the new thread's stable id after `run`. `KG_THREAD_ID`, `KG_PROJECT_ID`, and `KG_ENVIRONMENT_ID` fill omitted ids, except `archive`, `stop`, `delete`, `cancel`, and `move` require an explicit `<id>` or `--self`. Run `kg guide threads` for state definitions (`waiting`, `idle`, `busy`).

## Ask the person

```sh
kg thread ask $KG_THREAD_ID <title> --option <id=label> --option <id=label>
```

- Add `--describe <id=text>` for a subtitle under an option.
- Add `--other` to offer an Other row for a free-text answer.
- Returns the chosen option's text, the text typed under Other, or `cancel`.

## Start a child thread

For a chat thread (`--link acp`), pass the first prompt directly with `--prompt <text>` or `--prompt-file <path>` (`-` for stdin); it is sent after the session's options, so it cannot race them. Terminal threads refuse a prompt: use 2 steps (`run`, then `send` or `paste`).

```sh
kg thread run --project-id $KG_PROJECT_ID --parent-thread-id $KG_THREAD_ID --program claude --link acp --environment worktree --title <title> --prompt '<text>' --json
kg thread run --project-id $KG_PROJECT_ID --parent-thread-id $KG_THREAD_ID --program <program> --environment worktree --title <title> --json
kg thread send <id> <text>
```

- `--program`: command to run (`sh`, `claude`, `codex`, `opencode`, `pi`, etc.; check `kg program list --json`). Terminal model flags go inside `--program` (e.g. `'claude --model <name>'`).
- `--link acp`: creates a chat thread (`--program` is `claude`, `codex`, `agy`, `kimi`, `opencode`, or `pi`; kagan runs `pi --mode rpc` directly with no npm adapter—pass `--program pi`) instead of a terminal. Set agent options before the first send with `--option model=<value> --option effort=<value>` (change later with `kg thread option <id> <option> <value>`). Chat threads refuse `screen`, `resize`, and `paste`; only chat threads accept `--prompt`/`--prompt-file`.
- Give spawned threads clear prompts: objective, constraints, expected deliverable, validation, and what to report back.
- `--environment`:
  - `reuse:$KG_ENVIRONMENT_ID` — share this thread's folder.
  - `worktree` (default) — new git worktree from kagan's local branch (refused outside git; fetch first if needed); supports `worktree[:<base>[:<branch>]]`.
  - `project-default` — project's checkout; `personal` — fresh personal folder. See `kg guide environments` for more.
- `--parent-thread-id $KG_THREAD_ID`: nests the child under this thread and delivers results back here.
- `--lifecycle-owner-thread-id`: ties child lifetime to the owner. `--visibility hidden`: hides it from the sidebar while staying reachable by id.
- `--title`: names the thread. A program may rename its own thread once with `kg thread rename`; a name set in the window stays.

## Send prompts to a thread

- `kg thread send <id> <text>` — sends text + Enter (up to 1 MiB). If the agent is busy, it queues automatically; a queued send is not a failure, so do not resend it. `kg thread send <id> --file <path>` reads the text from a file (`-` for stdin).
- `kg thread paste <id> --file <path>` — pastes into a terminal thread without pressing Enter (`-` reads stdin).
- Use `--file` for long prompts or backticks: inside double quotes the shell expands backticks and `$(...)` before `kg` sees the text, silently corrupting Markdown or executing commands.

## Read results back

- **Automatic delivery (chat parents):** when a child's turn ends, asks, fails, or exits, kagan sends a `[kagan]` message into this chat with its title, id, and last replies. Children ending within 2 seconds arrive together. A terminal parent receives a typed line instead. Person-requested stop/cancel sends nothing; `--quiet` on `kg thread run` disables delivery.
- Follow the summary rather than dumping a child's full tool log into this context.

```sh
kg thread events <id> --kind message --limit 20 --order desc
kg thread events <id> --json
kg thread wait <id> --timeout-ms <ms>
kg thread wait-event <id> --kind <kind> --timeout-ms <ms>
kg thread screen <id> --scrollback
kg thread search <text>
kg thread interactions <id>
```

- `events` pages 200 events (max 1000); use `--before-seq <seq> --order desc`, `--after-seq`, or `--all` (search `--all` to check whether a thread ever received a message).
- `wait` returns `waiting`, `exited`, `failed`, `not-busy`, or `timeout`.
- `search` finds threads by title or kept terminal lines (hidden threads excluded; `--archived` includes archived). `interactions` lists pending interactions waiting for an answer.

## Queue, steer, move, stop, and archive

```sh
kg thread queue <id>
kg thread unqueue <id> <n>
kg thread edit-queued <id> <n> <text>
kg thread steer <id> <text>
kg thread edit-sent <id> <seq> <text>
kg thread continue <id> [--after <seq>] [--title <title>]
kg thread cancel <id>
kg thread stop <id>
kg thread move <id> --project-id <project>
kg thread parent <id> <parent-id>
kg thread parent <id> --clear
kg thread archive <id>
kg thread start-again <id>
kg thread get <id> --json
kg thread list --archived true --json
```

- `steer` (or `--message <n>`) cancels the running reply and sends this next.
- `edit-sent` reruns one of your sent chat messages from there (the replies after it leave the thread; offer it only where the agent can fork before that message).
- `continue` opens the same conversation in a new thread in the same folder (the agent's own fork; name it with `--title` or it keeps `<source> (continued)`).
- `parent` attaches a thread under another thread in the same project, or detaches it with `--clear` into its former section.
- `cancel` interrupts the reply and keeps the agent; `stop` ends the agent. Neither archives the thread. Treat a thread the person stopped as intentionally stopped unless they ask you to continue.
- `get` keeps `status: idle` on archived threads—check `archivedAt` before treating a thread as live.
- `archive` retires a finished thread (keeping history; `unarchive` restores it).
- `start-again` runs a stopped or recovered thread's program again in its folder. A resting thread does this when it is shown or sent text. Where the agent supports it, Start again resumes the saved conversation (`claude`, `codex`, `opencode`, `pi`, `kimi`, and an ACP thread whose agent can load one); otherwise it starts a new one and the thread says so.

## Approvals

Only the person approves plugin powers, `kg thread delete` (naming any personal folder it would remove), and `kg thread ask` questions in the app. Stop, archive, and unarchive do not ask.
