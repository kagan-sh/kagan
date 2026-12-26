---
name: kg-plugin-authoring
description: "Build, check, preview, install, or fix a kagan web plugin with kg plugin. The person approves powers."
---

# Authoring kagan Plugins (`kg plugin`)

You are in the kagan desktop IDE. Run `kg plugin types <path>` after upgrades or new host calls; rely on `kagan.d.ts`/`kagan-page.d.ts`. Powers are approved in the window, not `kg ui`.

## Workflow

1. `kg plugin new <name>` writes `kagan.json`, `main.js`, `kagan.d.ts`, `kagan-page.d.ts`, `ui/index.html`, `ui/app.js` (`dev.kagan.<name>`, demo command, left panel `hello`).
2. `kagan.json`: required `id` (reverse-DNS), `name`, `version`, `kagan` (`">=0.27.0"`), `entry`; add powers, settings, commands (`toggle` uses `setCommandState`/`setCommandTitle`; `header`/`menu` booleans), SVG `icon` <= 64 KiB, tools, cli, events, schedules, exports, themes, `ui`; never `"view"`, `ui.overlay`, string `ui.settings`, `gpui-*`.
3. Edit `main.js`/`ui/`. Check: `kg plugin check <path>`. Preview: `kg plugin preview start <path>` (`--interactive-approvals` for approvals); approve once, prefix `kg ui`, read `kg plugin logs <id>`, run `kg thread run` with printed `KG_DATA_DIR`/`KG_SOCKET`. Saves reload live; grown powers need restart; stop with printed `stop it:` line. Install `kg plugin install <path>`; share `kg plugin share <path>` after pushing.
4. References: `references/manifest.md`, `references/host-and-jobs.md`, `references/ui-controls.md`, `references/check.md`, `references/chat.md`, `references/share.md`.

## Design rules

- **Engine thread (not window UI):** fewest events; `thread.message` up to 25/s, return early unless `job.data.role === "user"`; one list call + `Map`, never per row.
- **State:** one object; `post` all after each change; rejected `post` = page closed, ignore; file changes serial on newest.
- **After `await`:** recheck; drop answers from an earlier thread or request; no thread on screen keeps the page.
- **Page updates:** row key = all it draws; keep unchanged-key elements; never rebuild inputs; keep text/focus/scroll; clear input after save.
- **Status:** loading, empty, not-found, error + cause + next step; fetch/save/list failures apart; keep old data.
- **Page files:** separate CSS/JS; inline `<style>`, `style=""`, `<script>` blocked. Theme variables only, controls shown at rest, fit 280 px.
- **Update:** old data opens; cache has shape number; no old `ETag` for old shape.
- **Tool in `kagan.json`:** `{"name":"add_item","description":"...","input":"schemas/add_item.json","scope":"all"}`; `input` is a JSON Schema file.

## Runtime rules (kg-script)

- **Entry:** ES module; default export ignored. Top-level `await` loop on `kagan/jobs` (`next`/`reply`/`fail`); 5 s sync load, 50 ms slice, 64 MiB, 1 MiB stack; heavy work `process.run`/`powers.sidecar` (`references/host-and-jobs.md`).
- **I/O:** refused `node:*`, `buffer`, `zlib`, `net`, `url`, `websocket`; no `Buffer`; `process.env` empty, `process.dataDir` is the data folder. `fetch`: `powers.fetch` grants only (HTTPS 443 or `http://127.0.0.1:<port>`, 8 MiB, 30 s). `fs/promises`: reads in roots, writes only `dataDir`, symlinks refused; `localStorage` sync JSON 1 MiB; never poll: `kagan/files` `watch`.
- **Pages:** HTML on `kagan-plugin://<id>/`; CSP blocks frames/forms; no powers. `window.kagan.post`/`request` → `page` jobs; plugin uses `kagan/panel` `post`/`load`; `.kagan-*` classes (`references/ui-controls.md`). `kg ui` refs `<panel-node-id>/<n>`, `panel.load` snapshot-only, page verbs need `kg plugin preview`, approvals stay native.
- **Outdated:** floor before 0.27.0, `"view"`, `ui.overlay` or string `ui.settings` = never loaded (`kg plugin list --json` says `outdated`); `gpui-*` import load error names 0.27.0; recover crashes with `--safe-mode`, `kg plugin logs <id>`.

Keep secrets in the script; use `textContent`. `openNewThread({ projectId? })`; sends carry host-stamped `origin`. `environment(id)` in `kagan/threads` takes `thread.environmentId`, not `thread.id`; `threads.list({ before })` compares `createdAt`, not `updatedAt`.
