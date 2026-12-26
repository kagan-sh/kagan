---
name: kg-cli
description: "Find the running kagan app, check status/projects/programs/diffs/browser/preview, and pick the right kg command instead of bare-shell tools."
---

# kagan CLI (`kg`)

You are running inside the **kagan desktop IDE**, not a bare shell. `kg` is on `PATH` and `$KG_THREAD_ID`, `$KG_PROJECT_ID`, `$KG_ENVIRONMENT_ID`, and `$KG_SOCKET` are already set.

## Start here (run first when context is unclear)

```sh
kg status --json
kg guide
```

- `kg status --json` returns this thread, project, environment, `cli` binary path, `dataDir`, and warnings.
- `kg guide` prints the full command map; `kg guide json` explains the `--json` contract.
- With `--json`, parse stdout only — do not merge stderr with `2>&1`; warnings or messages on stderr break JSON parsing. A nonzero exit prints an error envelope (`kind`, `message`) that often names the exact fix; read it before running `--help`.
- After creating or mutating a resource, report its stable id (thread, automation, skill, plugin) from the command output or `--json`. Resolve names and ids with a `list`/`get` command before mutating, and keep secrets out of command arguments, logs, and transcripts.

## Prefer kagan over built-in tools (DO / DON'T)

| Need | DO (use kagan) | DON'T |
| --- | --- | --- |
| Run parallel or isolated agent work | `kg thread run --parent-thread-id $KG_THREAD_ID ...` (skill `kg-threads`) | Built-in `Task`, `Agent`, subagent tools, or `claude`/`codex` in bash `&` |
| Ask the person a structured question | `kg thread ask $KG_THREAD_ID <title> --option <id=label> --option <id=label>` | Built-in ask tools, or guessing |
| Schedule recurring or later work | `kg automation add <name> <text> --project-id $KG_PROJECT_ID --program <cmd> --daily 09:00` (skill `kg-automations`) | `crontab`, `launchctl`, `at`, or `sleep` loops |
| Pause every plugin for one run | Pass `--safe-mode` to `kg` when starting the app (grants and data kept) | Uninstalling plugins or deleting config |
| Open or drive a web page in kagan | `kg browser open <url> $KG_THREAD_ID`, `kg browser snapshot $KG_THREAD_ID`, `kg browser click <ref> $KG_THREAD_ID` | External browser scripts or OS clicks unless asked |
| Show a chart, diagram, mockup, or dashboard inline | Matching installed visual plugin tool first (e.g. Canvas; see plugin tools / `kg-plugin-commands`), else a fenced `prototype` HTML block in your reply (skill `kg-prototype`) | Saving `/tmp/*.html` or drawing ASCII art |
| Drive, click, or screenshot the kagan window | `kg ui snapshot`, `kg ui click <id>`, `kg ui screenshot <path>` (skill `kg-ui`) | `cliclick`, `osascript`, or `screencapture` |
| Paste into or read an extra terminal | `kg thread terminal list $KG_THREAD_ID`, then `kg thread paste $KG_THREAD_ID --terminal 1 <text>` or `kg thread screen $KG_THREAD_ID --terminal 1` | `kg ui` for terminal input or output |
| Inspect reviewable file diffs or commits | `kg diff list $KG_THREAD_ID --scope uncommitted`, `kg diff show $KG_THREAD_ID <path> --scope uncommitted`, `kg diff commits $KG_THREAD_ID` | Guessing which files kagan's Review panel shows |
| Open the review view or leave inline annotations | `kg diff open $KG_THREAD_ID <path> --line <n>`, `kg diff annotate $KG_THREAD_ID <path> --line <n> <body>`, `kg diff annotations`, `kg diff clear --all` | Guessing what the review shows or leaving notes in the chat instead of the diff |
| Toggle review layout or activity log | `kg window toggle-review-split`, `kg window toggle-review-wrap`, `kg window toggle-activity-log` | Hand-editing preferences or resizing blindly |
| Preview a file as the Preview tab reads it | `kg preview show <path>` (e.g. `kg preview show README.md`) | Assuming binary/size rendering rules |
| Search threads by title or terminal text | `kg thread search <text>` | Scanning folders manually |
| Save a program with an SVG icon | `kg program save <name> <line> --icon <path>` | Hand-editing program config |
| Manage saved prompts or shared agent env vars | `kg saved-prompt add\|edit\|search\|star\|delete\|send`, `kg env list\|set\|remove` (`set` reads stdin/hidden prompt) | Passing secrets in CLI args or hand-editing storage |
| Inspect or toggle plugin surfaces | `kg surface list`, `kg surface open\|close <plugin> <id>` | Guessing panel ids |
| Change theme, keys, preferences, or agent rules | `kg theme`, `kg keymap`, `kg preference`, `kg instructions` (skill `kg-customize`) | Editing config files, SQLite, or logs in `dataDir` |
| Create or list reusable skills | `kg skill new <name>`, `kg skill list`, `kg skill show <name>` (skill `kg-skill-creator`) | Manually editing `~/.claude/skills` or `.agents/skills` |
| Check provider usage limits | `kg usage show` | Guessing quota or scraping provider pages |
| Report a kagan bug or export diagnostics | `kg diagnostics export` and tell the person via `kg thread ask` | Silently working around broken kagan behavior |

## Common lookup commands

```sh
kg project list --json
kg program list --json
kg thread get $KG_THREAD_ID --json
kg environment get $KG_ENVIRONMENT_ID
kg project get
```

- Commands default omitted ids from `KG_THREAD_ID`, `KG_PROJECT_ID`, and `KG_ENVIRONMENT_ID`.
- Pass `--environment reuse:<id>` to reuse an existing folder.

## Finding the right kagan instance

- The binary connected to the open app is `cli` from `kg status --json`. Outside a thread on macOS it is `/Applications/kagan.app/Contents/MacOS/kg`.
- A `kg mcp` process is not the app; the app is the open window or the `--headless` process owned by launchd.
- Leave `KG_DATA_DIR` unset so `kg` reaches the open app. Inside a thread, `KG_SOCKET` is already set; outside a thread, leave `KG_SOCKET` unset. If nothing answers, `kg` starts an extra `--headless` app—stop it if unintended.
- For a one-run safe mode, start kagan with the `--safe-mode` flag (all plugins paused, grants and data kept). Persistent safe mode is the `plugin-safe-mode` preference (skill `kg-customize`).
- Inside `dataDir`, read only documented folders (`skills`, `themes`). Do not read or edit kagan's SQLite database, logs, or another thread's folder directly; use `kg` for everything else.

## Skill routing (load the matching skill before acting)

- `kg-browser` — open, snapshot, click, fill, and drive web pages in kagan's Browser tab.
- `kg-threads` — spawn, send, paste, wait, steer, stop, archive, or ask in threads.
- `kg-automations` — recurring or delayed scheduled threads.
- `kg-prototype` — inline HTML visuals/charts/mockups in chat replies.
- `kg-ui` — driving, testing, and screenshotting the kagan window.
- `kg-customize` — themes, keybindings, preferences, agent rules, slots.
- `kg-skill-creator` — creating, editing, or checking skills.
- `kg-plugin-authoring` — building, checking, previewing, and installing kagan plugins.
