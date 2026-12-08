---
name: kg-automations
description: "Create or change a kagan automation: a prompt, a program line and a time that starts a thread while kagan is open."
---

# Automations

An automation starts a thread on a time you choose and sends it a text. It runs only while kagan is
open. `kg automation --help` is the live flag list; `kg guide` names the chapter. Pass `--json`
when the output decides the next command. A nonzero exit is a failure.

## When one is the right tool

Use one when the work should happen later or again without the person: a morning summary, a weekly
report, a check every few hours. The thread it starts is an ordinary kagan thread, with the same
program, folder and approvals. Do not use one to wait for something in this thread: `kg thread
wait` blocks on it, and a child that ends arrives as a `[kagan]` message in a chat parent.

## Create one

```sh
kg automation add "Morning report" \
  --project-id <id> --program 'claude --model opus' \
  --weekdays 09:00
```

- `--project-id` is required, or `KG_PROJECT_ID` supplies it.
- The second positional argument is the text sent once the program runs. There is no flag for it:
  `kg automation add <NAME> <TEXT>`.
- Exactly one time: `--every <MINUTES>` (1 to 1440), `--daily <HH:MM>`, `--weekdays <HH:MM>`,
  `--cron "<five fields>"`, or `--in <MINUTES>` for one run from now. Clock times and cron are read
  on this machine's local time.
- `--environment` chooses the folder, as `kg thread run` does: `project-default` (the default),
  `worktree`, `personal`, `project-on:checkout:<branch>`, or `reuse:<environment-id>`.
- `--link terminal|acp` chooses a terminal or the agent's own chat connection. A known agent
  started without it runs in a terminal.
- `--option model=<value> --option effort=<value>` sets the agent's own options before the first
  message. It needs `--link acp`, and a value the agent does not offer fails that run.
- A model or effort flag on a terminal program belongs in `--program`.

## Change one

```sh
kg automation update <id> --name "Evening report"
kg automation update <id> --weekdays 18:30
kg automation update <id> --in 30
```

A field you leave out keeps its value. Naming a time moves the next run to it and does not start a
run now. The program, folder, options and text change the same way.

## Read and run

```sh
kg automation list [--project-id <id>]
kg automation run <id>
```

`list` prints every automation with its time, environment, options and runs, each run with its
thread, start time and whether the person pressed Run now. `run` starts a thread now and keeps it
as a manual run; the next time does not move, and it is refused while the last run is still going.

## Pause, resume, delete

```sh
kg automation pause <id>
kg automation resume <id>
kg automation delete <id>
```

A paused automation starts no thread; one it already started keeps running. Resume starts a run
at once when the time already passed. Delete asks the person in the app, so it waits for the
answer.

## Show the page

```sh
kg automation open [--project-id <id>]
```

Opens the automations page in the window, with a new automation's sentence waiting for its time in that project.
An automation that keeps failing pauses itself after three failed runs in a row and says so in the
activity log; `resume` starts a new streak.
