---
name: kg-automations
description: "Schedule a recurring or one-shot kagan thread (every N min, daily, weekdays, cron, --in). Use instead of cron/sleep; not for waiting on a child."
---

# Automations (`kg automation`)

You are running inside the **kagan desktop IDE**. An automation starts an ordinary kagan thread on a schedule and sends it a prompt. Automations run only while kagan is open.

## Prefer kagan over built-in tools (DO / DON'T)

| Need | DO (use kagan) | DON'T |
| --- | --- | --- |
| Run a recurring job (every N min, daily, weekdays, cron) | `kg automation add <name> <text> --project-id $KG_PROJECT_ID --program <cmd> --weekdays 09:00` | NEVER use `crontab`, `launchctl`, `systemd`, or `while true; do sleep ...` |
| Run a one-shot delayed task (in N minutes) | `kg automation add <name> <text> --project-id $KG_PROJECT_ID --program <cmd> --in 30` | NEVER use `at` or background `sleep 1800 && ...` |
| Wait for a running child thread right now | `kg thread wait <id> --timeout-ms <ms>` or wait for `[kagan]` message (skill `kg-threads`) | Do NOT create an automation to wait on a child |
| Trigger a saved automation immediately | `kg automation run <id>` | Do not recreate the automation |

Pass `--json` when the output decides the next command. After creating or updating, report the automation's stable `id` so the person can run, update, or pause it. Run `kg automation --help` for the live flag list.

## Create one

```sh
kg automation add <name> <text> --project-id $KG_PROJECT_ID --program claude --weekdays 09:00
```

- Positional args: `<name>` first, `<text>` (the prompt sent once the program starts) second. There is no `--text` flag on `add`; on `update`, use `--text <text>` instead (contrast: `add` is positional, `update` is a flag).
- `--project-id` defaults to `KG_PROJECT_ID`.
- Pass **exactly one** time flag (local machine time):
  - `--every <minutes>` (1 to 1440)
  - `--daily <HH:MM>`
  - `--weekdays <HH:MM>`
  - `--cron "<five-fields>"`
  - `--in <minutes>` (one-shot run from now, 1 to 1440)
- `--environment`: `project-default` (default), `personal`, `worktree[:<base>[:<branch>]]`, `project-on:checkout:<branch>`, or `reuse:<environment-id>`.
- `--link terminal|acp`: terminal (default) or agent chat connection (`--program` is `claude`, `codex`, `agy`, `kimi`, `opencode`, or `pi`; kagan adds `--mode rpc` for `pi` automatically, so pass `--program pi`).
- `--option model=<value> --option effort=<value>`: requires `--link acp`. For terminal programs, put model flags inside `--program` (e.g. `'claude --model opus'`).

## Update, list, run, pause, resume, delete, open

```sh
kg automation list --project-id $KG_PROJECT_ID --json
kg automation update <id> --name <name> --text <text> --weekdays 18:30
kg automation update <id> --in 30
kg automation update <id> --text <text> --link acp --option model=<value>
kg automation run <id>
kg automation pause <id>
kg automation resume <id>
kg automation delete <id>
kg automation open --project-id $KG_PROJECT_ID
```

- `update` keeps omitted fields unchanged; changing the time moves the next run without starting one now. It takes the new prompt as `--text <text>`.
- `run` starts a manual thread immediately without moving the next scheduled time (refused if the previous run is still running).
- `pause` stops future runs while leaving any running thread alone; `resume` runs immediately if a due time already passed.
- An automation pauses itself after 3 failed runs in a row (`resume` resets the streak).
- `delete` asks the person for approval in the app and waits for their answer.
- `open` shows the Automations page in the kagan window.
