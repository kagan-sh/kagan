---
name: kg-cli
description: Find the running kagan app, read status, list projects and programs, and choose the right kg command. Use before acting in a thread, when kg is not found, or when a command needs the project, environment, or data folder.
---

Read `kg guide` for the concepts and command map, and `kg guide json` for the `--json` contract. `kg status --json` gives this thread, project, environment, `cli`, `dataDir`, and warnings; `kg usage show` checks provider usage limits. Read the relevant chapter (`kg guide threads`, `projects`, `environments`, `plugins`, `skills`, `ui`, or `customize`) before changing work. Pass `--json` when the output decides the next command. A nonzero exit returns an error envelope (`kind`, `message`) and often names the command to run instead; invalid-value errors list the accepted values.

The binary that talks to the open app is `cli` from `kg status --json`. Outside a thread, `kg` may not be on PATH (on macOS it is `/Applications/kagan.app/Contents/MacOS/kg`). A `kg mcp` process is not the app; the app is the open window or the `--headless` process owned by launchd.

Leave `KG_DATA_DIR` unset so `kg` reaches the open app. In a thread, `KG_SOCKET` already points to that app; outside a thread, leave `KG_SOCKET` unset. If nothing answers, `kg` starts a second `--headless` app—stop that extra process if it was unintended. See `kg guide json` for socket paths.

`dataDir` from `kg status --json` is kagan's own folder. Read only the documented folders there (such as `skills` and `themes`), and use `kg` for everything else rather than reading kagan's database, logs, or another thread's folder directly.

Commands default omitted ids from `KG_THREAD_ID`, `KG_PROJECT_ID`, and `KG_ENVIRONMENT_ID`. Use `kg project list --json`, `kg thread get <id> --json`, `kg program list --json`, `kg environment get <id>`, and `kg project get` to inspect ids and folders; pass `--environment reuse:<id>` for an existing folder.

See `kg-plugin-authoring` for plugins and powers approval, `kg-ui` for driving the window, `kg-threads` for creating and operating threads, and `kg guide customize` for appearance, keys, preferences, agent rules, and skills.
