---
name: kg-plugin-authoring
description: "Build, check, preview, install, or fix a kagan web plugin with kg plugin. The person approves powers."
---

# Authoring kagan Plugins (`kg plugin`)

You are in the **kagan desktop IDE**. Run `kg plugin types <path>` after upgrades or new host calls; rely on `kagan.d.ts` and `kagan-page.d.ts`. The person approves powers in the window, not `kg ui`.

## Workflow

1. `kg plugin new <name>` writes `kagan.json`, `main.js`, `jsconfig.json`, `README.md`, `kagan.d.ts`, `kagan-page.d.ts`, `ui/index.html`, `ui/app.js` (id `dev.kagan.<name>`, command and left panel `hello`).
2. Edit `kagan.json`: required `id` (reverse-DNS), `name`, `version`, `kagan` (`">=0.27.0"`), `entry` (`"main.js"`); add powers, settings, commands, tools, cli, events, schedules, exports, themes, `ui`. Never declare `"view"`, `ui.overlay`, string `ui.settings` or `gpui-*`.
3. Edit `main.js` and `ui/` pages. Validate with `kg plugin check <path>`. Preview with `kg plugin preview start <path>`: approve once, prefix `kg ui`, `kg plugin logs <id>` and `kg thread run` (`--program <program> --project-id personal --environment personal`) with the printed `KG_DATA_DIR`/`KG_SOCKET`. Saves reload live (`watch.log`; grown powers need restart); stop with its printed `stop it:` line (no env vars). Install with `kg plugin install <path>` (no env); share with `kg plugin share <path>` after pushing.
4. Read: `references/manifest.md`, `references/host-and-jobs.md`, `references/ui-controls.md`, `references/check.md`, `references/chat.md`, `references/share.md`.

## Runtime rules (kg-script)

- **Entry:** an ES module; default export ignored. Top-level code runs on load (5 s sync budget); use top-level `await` with a `next()`/`reply()`/`fail()` loop from `kagan/jobs`. Each JS slice has 50 ms (timers clamp to 4/10 ms); 64 MiB memory, 1 MiB stack. Short: `process.run`; long: `powers.sidecar`.
- **Standard modules:** `path`, `os`, `process` (`env` empty, `platform`, `arch`, `dataDir`), `crypto` (`randomBytes`, `randomUUID`, `getRandomValues`, `createHash("sha256")`), `console`; globals timers, `queueMicrotask`, `TextEncoder`/`TextDecoder`, `URL`/`URLSearchParams`, `crypto`, `fetch`, `localStorage`. Refused: `node:*`, `buffer`, `zlib`, `net`, `url`, `websocket`; no `Buffer`.
- **fetch:** `powers.fetch` entries only (HTTPS 443 or loopback `http://127.0.0.1:<port>` (a `localhost` grant is stored as `127.0.0.1`)); other IP literals refused; no proxy; redirects re-authorized; 8 MiB cap; 30 s.
- **fs/promises:** `readFile`, `writeFile`, `mkdir`, `readdir`, `stat`, `unlink`, `rename`, `exists`; relative paths resolve in the data folder; reads stay in read roots (64 MiB), writes only in the data folder (8 MiB), symlink escapes refused. **localStorage** is sync JSON there, 1 MiB cap.
- **Watches:** never poll; use `kagan/files` `watch` and `post`.
- **Web panels & page requests:** HTML in the plugin folder on `kagan-plugin://<id>/`; CSP blocks frames/forms; pages have no powers. `window.kagan.post`/`request` sends `page` jobs `{ panelId, message }` (1 MiB, 64 in flight, 10 s); plugin uses `kagan/panel` `post`/`load` and page `kagan` event. Theme classes: `.kagan-button` (`.primary`), `.kagan-card`, `.kagan-row`, `.kagan-field`, `.kagan-chip`, `.kagan-empty`, `.kagan-menu`/`.kagan-menu-item`, `.kagan-select`, `.kagan-status` (`data-status`), `.kagan-markdown`.
- **`kg ui` on pages:** panel is a document named by title; refs `<panel-node-id>/<n>`; snapshot works in any window, while `kg ui click|fill|press|select|scroll|drag` and `kg surface click|fill|type|press|select|scroll` run only in a `kg plugin preview` window; `panel.load` address is snapshot-only. Approvals stay native; `kg ui` cannot answer.
- **Outdated & floor:** declare `"kagan": ">=0.27.0"`. A floor before 0.27.0, `"view"`, `ui.overlay` or string `ui.settings` is outdated: never loaded or registered; `kg plugin list --json` says `outdated`; `kg plugin check` refuses it. A `gpui-*` import fails load with `Made for kagan's old plugin UI. Update it to a version for kagan 0.27.0 or later.`

Use `kagan.d.ts`; keep secrets in the script; render untrusted text with `textContent`.
