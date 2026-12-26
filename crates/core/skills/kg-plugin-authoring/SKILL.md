---
name: kg-plugin-authoring
description: "Build, check, preview, install, or fix a kagan web plugin with kg plugin. The person approves powers."
---

# Authoring kagan Plugins (`kg plugin`)

You are in the **kagan desktop IDE**. Run `kg plugin types <path>` after upgrades or new host calls; rely on `kagan.d.ts` and `kagan-page.d.ts`. The person approves powers in the window, not `kg ui`.

## Workflow

1. `kg plugin new <name>` writes `kagan.json`, `main.js`, `kagan.d.ts`, `kagan-page.d.ts`, `ui/index.html`, `ui/app.js` (id `dev.kagan.<name>`, demo command and left panel `hello`).
2. Edit `kagan.json`: required `id` (reverse-DNS), `name`, `version`, `kagan` (`">=0.27.0"`), `entry` (`"main.js"`); add powers, settings, commands (including `"kind": "toggle"` with `setCommandState`/`setCommandTitle`, `"header": true`, `"menu": true`), SVG `icon` paths (`.svg`, <= 64 KiB), tools, cli, events, schedules, exports, themes, `ui`. Never declare `"view"`, `ui.overlay`, string `ui.settings` or `gpui-*`.
3. Edit `main.js` and `ui/` pages. Validate with `kg plugin check <path>`. Preview with `kg plugin preview start <path>` (add `--interactive-approvals` for approval UI): approve once, prefix `kg ui`, read `kg plugin logs <id>`, and run `kg thread run` with its printed `KG_DATA_DIR`/`KG_SOCKET`. Saves reload live; grown powers need restart, and stop with the printed `stop it:` line. Install with `kg plugin install <path>`; share with `kg plugin share <path>` after pushing.
4. Read references as needed: `references/manifest.md` for manifest, icons, status, `header`/`menu`; `references/host-and-jobs.md` for jobs, modules, host calls and provenance; `references/ui-controls.md` for panels, theme, page bridge; `references/check.md` for check diagnostics; `references/chat.md` for chat slots; `references/share.md` for publishing.

## Design rules

- **The script shares the plugins' engine thread, not the window's UI thread.** Subscribe to the fewest events. A chat agent's reply arrives as `thread.message` pieces, up to 25 a second per chat: return first unless `job.data.role === "user"`. Do one list call and a `Map`, never one call per row.
- **State:** keep one state object in the script and `post` all of it after each change. A rejected `post` means the page is closed now; ignore it. Run changes to a file one after another, each on the newest content.
- **After an `await`, look again:** drop an answer that belongs to an earlier thread or request. With no thread on screen, keep the page as it is.
- **Page updates:** give each row a key made of all it draws, keep the elements whose key did not change, and never build an input again. Typed text, focus and scroll stay. Clear an input only after its save succeeded.
- **Say what is going on:** loading, empty, nothing found, and an error with its real cause and the next step. Handle fetch, save and list failures apart. Keep the old data in view.
- **Page files:** CSS and JavaScript live in their own files; an inline `<style>`, `style=""` or `<script>` is blocked. Use theme variables only, show every control at rest, and fit 280 px.
- **Update:** old data must open. Give a cache a shape number, and send no old `ETag` for an old shape.
- **Tool in `kagan.json`:** `{ "name": "add_item", "description": "...", "input": "schemas/add_item.json", "scope": "all" }`; `input` is a JSON Schema file.

## Runtime rules (kg-script)

- **Entry:** ES module; default export ignored. Top-level code runs on load (5 s sync budget); use top-level `await` with `next()`/`reply()`/`fail()` from `kagan/jobs`; 50 ms CPU per slice (timers clamp 4/10 ms), 64 MiB memory, 1 MiB stack. Heavy work: `process.run` or `powers.sidecar`.
- **Modules:** `path`, `os`, `process` (`env` empty, `platform`, `arch`, `dataDir`), `crypto`, `console`, timers, `queueMicrotask`, `TextEncoder`/`TextDecoder`, `URL`/`URLSearchParams`, `fetch`, `localStorage`. Refused: `node:*`, `buffer`, `zlib`, `net`, `url`, `websocket`; no `Buffer`.
- **fetch:** `powers.fetch` entries only (HTTPS 443 or loopback `http://127.0.0.1:<port>`); other IP literals refused; no proxy; redirects re-authorized; 8 MiB cap; 30 s.
- **fs/promises:** `readFile`, `writeFile`, `mkdir`, `readdir`, `stat`, `unlink`, `rename`, `exists`; relative paths resolve in the data folder; reads stay in read roots (64 MiB), writes only in the data folder (8 MiB), symlink escapes refused. **localStorage** is sync JSON there (1 MiB). Never poll: use `kagan/files` `watch`.
- **Pages:** HTML in the plugin folder on `kagan-plugin://<id>/`; CSP blocks frames/forms; no powers. `window.kagan.post`/`request` sends `page` jobs `{ panelId, message }`; plugin uses `kagan/panel` `post`/`load` and page `kagan` event. Use the `.kagan-*` classes in `references/ui-controls.md`.
- **`kg ui` on pages:** titled document; refs `<panel-node-id>/<n>`; snapshot reads any window; page verbs and `kg surface` mutators need `kg plugin preview`; `panel.load` is snapshot-only. Approvals stay native; `kg ui` cannot answer.
- **Outdated & floor:** declare `"kagan": ">=0.27.0"`. A floor before 0.27.0, `"view"`, `ui.overlay` or string `ui.settings` is outdated: never loaded; `kg plugin list --json` says `outdated`; `kg plugin check` refuses it. A `gpui-*` import fails load with `Made for kagan's old plugin UI. Update it to a version for kagan 0.27.0 or later.` Recover a crashing plugin with `--safe-mode` (or `plugin-safe-mode`) and read `kg plugin logs <id>`.

Keep secrets in the script; render untrusted text with `textContent`. Host calls include `openNewThread({ projectId? })`; sends carry host-stamped `origin`. `environment(id)` from `kagan/threads` takes `thread.environmentId`, not `thread.id`; `threads.list({ before })` compares against `createdAt`, not `updatedAt`.
