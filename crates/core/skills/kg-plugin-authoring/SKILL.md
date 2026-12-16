---
name: kg-plugin-authoring
description: "Build, check, preview, install, or fix a kagan plugin (panel, command, agent tool, or skill) with kg plugin. The person approves powers."
---

# Authoring kagan Plugins (`kg plugin`)

You are running inside the **kagan desktop IDE**. The running app is the contract: run `kg plugin types <path>` after upgrading kagan or before calling any new host function/component.

## Prefer kagan plugin workflow (DO / DON'T)

| Need | DO (use kagan) | DON'T |
| --- | --- | --- |
| Start a new plugin | `kg plugin new <name>` | Do not hand-craft manifest boilerplate manually |
| Draw clickable UI controls | Use `KgButton`, `KgInput`, `KgTextarea` from `gpui-component` with stable ids | NEVER use plain `Button` (`kg ui` cannot click it and `kg plugin check` warns) |
| Validate before installing | `kg plugin check <path>` | Do not skip check and install broken manifests |
| Test a plugin live | `kg plugin preview start <path>` + `KG_DATA_DIR=... KG_SOCKET=... kg ui ...` | Do not test by driving the person's main kagan window |
| Approve plugin powers | Let the person approve in the kagan window | NEVER answer approvals or click Approve with `kg ui` |

## Read only the relevant reference

- `references/manifest.md` — all optional `kagan.json` fields (contributions, settings, powers, events, schedules, calls).
- `references/host-and-jobs.md` — starter job loop, job kinds, and host calls.
- `references/ui-controls.md` — fields, web pages, and drag and drop.
- `references/chat.md` — replacing the ACP chat slot (`kagan/chat`) and adding prompt buttons.
- `references/check.md` — what `kg plugin check` refuses vs skips.
- `references/share.md` — plugin index entry, team index, and teammate install.

## Build order

1. **Scaffold:** `kg plugin new <name>` writes `kagan.json`, `main.js`, `jsconfig.json`, `kagan.d.ts` (id `dev.kagan.<name>`, keyless command `hello`—bind via `kg keymap set <id>:hello <key>`; `"header": true` + `"when": "thread"` puts the command at the top of the thread actions menu).
2. **Manifest (`kagan.json`):** required fields are `id` (reverse-DNS), `name`, `version`, `kagan` (`">=0.1.0"`), and `entry` (`"main.js"`).
3. **Views & jobs (`main.js`):** default export is a View whose `init` starts the job loop; named exports match manifest views.
4. **Controls:** use `KgButton` from `gpui-component` with stable ids for every clickable control.
5. **Chat slot:** a `center` panel with `"replaces": "chat"`, `"follows": "thread"`, and `"areas": ["chat"]` draws ACP transcripts with `kagan/chat`; `"prompt": true` places a command before Send.
6. **Check:** `kg plugin check <path>` validates manifest, entry, contributions, host exports, and component schemas. Fix every error first.
7. **Preview:** `kg plugin preview start <path>` starts an isolated kagan and waits for the person to approve once. Prefix every QA command with the `KG_DATA_DIR` and `KG_SOCKET` it prints (`kg ui snapshot`, `kg ui click <id>`, `kg plugin logs <id>`). Saves reload live (errors go to `watch.log`; added powers fail with `powers grew`, so restart preview). Inside preview, `kg thread run` takes `--project-id personal --environment personal`. Stop with `kg plugin preview stop <id>` (no env vars).
8. **Install:** `kg plugin install <path>` (without preview env vars); the person approves again.
9. **Share:** commit, push, then run `kg plugin share <path>`.

Rely only on APIs in `kagan.d.ts`; unavailable host areas fail explicitly. A chat plugin draws; the host handles input and approvals.
