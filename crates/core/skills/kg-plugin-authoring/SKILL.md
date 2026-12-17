---
name: kg-plugin-authoring
description: "Build, check, preview, install, or fix a kagan plugin (panel, command, agent tool, or skill) with kg plugin. The person approves powers."
---

# Authoring kagan Plugins (`kg plugin`)

You are running inside the **kagan desktop IDE**. The running app is the contract: run `kg plugin types <path>` after upgrading kagan or before calling any new host function.

## Prefer kagan plugin workflow (DO / DON'T)

| Need | DO (use kagan) | DON'T |
| --- | --- | --- |
| Start a new plugin | `kg plugin new <name>` | Do not hand-craft manifest boilerplate manually |
| Draw UI | Write HTML/CSS/JS pages under `ui/` and declare panels with `"web": "ui/index.html"` | NEVER declare `"view"`, `ui.overlay` or string `ui.settings` (outdated and refused) |
| Style controls | Link `/__kagan/theme.css`, use theme CSS variables and `.kagan-button`/`.kagan-card` | Do not depend on native gpui-kit components; none are drawn |
| Validate before installing | `kg plugin check <path>` | Do not skip check and install broken manifests |
| Test a plugin live | `kg plugin preview start <path>` + `KG_DATA_DIR=... KG_SOCKET=... kg ui ...` | Do not test by driving the person's main kagan window |
| Approve plugin powers | Let the person approve in the kagan window | NEVER answer approvals or click Approve with `kg ui` |

## Read only the relevant reference

- `references/manifest.md` — all optional `kagan.json` fields (contributions, settings, powers, events, schedules, calls).
- `references/host-and-jobs.md` — starter job loop, job kinds, and host calls.
- `references/ui-controls.md` — web pages, HTML controls, page bridge and theme.
- `references/chat.md` — replacing the ACP chat slot (`kagan/chat`) and adding prompt buttons.
- `references/check.md` — what `kg plugin check` refuses vs skips.
- `references/share.md` — plugin index entry, team index, and teammate install.

## Build order

1. **Scaffold:** `kg plugin new <name>` writes `kagan.json`, `main.js`, `jsconfig.json`, `kagan.d.ts`, `ui/index.html`, and `ui/app.js` (id `dev.kagan.<name>`, keyless command `hello`—bind via `kg keymap set <id>:hello <key>`; `"header": true` + `"when": "thread"` puts the command at the top of the thread actions menu).
2. **Manifest (`kagan.json`):** required fields are `id` (reverse-DNS), `name`, `version`, `kagan` (`">=0.27.0"`), and `entry` (`"main.js"`).
3. **Entry & jobs (`main.js`):** default-export class whose `init` starts the job loop with `cx.spawn` and `next()`; its `render()` returns nothing. No native view is drawn.
4. **Pages (`ui/`):** each panel is HTML/CSS/JS served from the plugin folder. It talks to the script with `window.kagan.post`/`request` and the `kagan` event; the script receives `page` jobs `{ panelId, message }` and replies or calls `post(panelId, message)`.
5. **Chat slot:** a `center` panel with `"replaces": "chat"`, `"follows": "thread"`, `"web": "ui/chat.html"` and `"areas": ["chat"]` draws an ACP transcript body with `kagan/chat`; `"prompt": true` places a command before Send.
6. **Check:** `kg plugin check <path>` validates manifest, web page paths, entry default export, JavaScript syntax, and host imports. Fix every error first.
7. **Preview:** `kg plugin preview start <path>` starts an isolated kagan and waits for the person to approve once. Prefix every QA command with the `KG_DATA_DIR` and `KG_SOCKET` it prints (`kg ui snapshot`, `kg ui click <ref>`, `kg plugin logs <id>`). Saves reload live (errors go to `watch.log`; added powers fail with `powers grew`, so restart preview). Inside preview, `kg thread run` takes `--project-id personal --environment personal`. Stop with `kg plugin preview stop <id>` (no env vars).
8. **Install:** `kg plugin install <path>` (without preview env vars); the person approves again.
9. **Share:** commit, push, then run `kg plugin share <path>`.

Rely only on APIs in `kagan.d.ts`; unavailable host areas fail explicitly. A chat plugin draws the transcript body; the host handles input and approvals.
