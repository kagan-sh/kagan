---
name: kg-cli
description: Find the running kagan app, read status, list projects and programs, and choose the right kg command. Use before acting in a thread, when kg is not found, or when a command needs the project, environment, or data folder.
---

Read `kg guide` for the concepts and the command map, and `kg guide json` for the `--json` contract. `kg status --json` is this thread. Read one chapter with `kg guide threads`, `projects`, `environments`, `plugins`, `skills`, `ui` or `customize` before changing work. Pass `--json` when the output decides the next command, and treat a nonzero exit as a failure: the error envelope has `kind` and `message`, and the command often adds a line naming the call to make instead. A command that refuses a value lists the values it accepts, so read the error before looking for the answer anywhere else.

The binary that talks to the open app is `cli` from `kg status --json`. Outside a thread, `kg` may not be on PATH. On macOS it is `/Applications/kagan.app/Contents/MacOS/kg`. A `kg mcp` process is not the app. The app is the open window, or the `--headless` process whose parent is launchd.

Leave `KG_DATA_DIR` unset, so `kg` reaches the open app. In a thread, `KG_SOCKET` is already that app's socket. Outside a thread, leave `KG_SOCKET` unset. If nothing answers, the command starts a second app. If a new `--headless` process appears, stop it. The socket paths and the macOS binary are in `kg guide json`.

`kg status --json` names the `dataDir`, which is kagan's own folder. Read the files a guide names there, such as `skills` and `themes`, and ask `kg` for anything else: its database, its logs and another thread's folder are not yours to read.

A command that names no folder or id takes it from `KG_THREAD_ID`, `KG_PROJECT_ID` and `KG_ENVIRONMENT_ID`. `kg project list --json` has each project's `id`, `path` and remote; `kg thread get <id> --json` has a thread's `environmentId` and its `link`, `terminal` or `acp`; `kg program list --json` has the programs `--program` accepts. An environment has no `list`: `kg thread get` names a thread's `environmentId`, `kg environment get <id>` gives its folder, and `kg project get` gives a project's folder; pass `--environment reuse:<id>` for a folder that already exists.

Plugin install and powers approval are kg-plugin-authoring. Driving the open window is kg-ui. Creating and operating a thread, a chat included, is kg-threads. To change the look, keys, preferences, agent rules, or skill folders, read `kg guide customize`.
