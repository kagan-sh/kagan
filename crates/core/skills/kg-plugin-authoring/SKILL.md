---
name: kg-plugin-authoring
description: "Build, check, install, or fix a kagan web plugin with kg plugin. The person approves powers."
---

# Authoring kagan Plugins (`kg plugin`)

You are in kagan. Run `kg plugin types <path>` after upgrades or new host calls; rely on `kagan.d.ts`/`kagan-page.d.ts`. The window approves powers, not `kg ui`.

## Workflow

1. `kg plugin new <name>` writes `kagan.json`, `main.js`, `kagan.d.ts`, `kagan-page.d.ts`, `ui/index.html`, `ui/app.js` (`dev.kagan.<name>`, demo command, left `hello`).
2. `kagan.json`: required `id` (reverse-DNS), `name`, `version`, `kagan` (`">=0.27.0"`), `entry`; powers, settings, commands (`toggle`: `setCommandState`/`setCommandTitle`; `header`/`menu` flags), SVG `icon` <= 64 KiB, tools, cli, events, schedules, themes, `ui`; unknown keys such as `"view"`, `ui.overlay`, `replaces` or `store` are refused.
3. Edit `main.js`/`ui/`. Check `kg plugin check <path>`. Install `kg plugin install <path>`; the person approves once. Run `kg plugin dev <path>` or `kg plugin reload <id>` on edits (grown powers restart and ask again), and read `kg plugin logs <id>`. Share with `kg plugin share <path>` once pushed.
4. References: `references/manifest.md`, `references/host-and-jobs.md`, `references/ui-controls.md`, `references/check.md`, `references/share.md`.

Open-ended plugin? Read `references/design-and-prototype.md`: grill with `thread_ask`, install 2–3 variants so the person views them, then build their pick. Skip for a spec, fix, or one-shot.

## Design rules

- **Engine thread:** fewest events; `thread.message` up to 25/s, skip unless `job.data.role === "user"`; one list call + `Map`, never per row.
- **State:** one object; `post` all each change; rejected `post` = page closed, ignore; file writes serial on newest.
- **After `await`:** recheck; drop answers from old thread/request; no thread on screen keeps page.
- **Page updates:** row key = all it draws; keep same-key elements; never rebuild inputs; keep text/focus/scroll; clear input after save.
- **Status:** loading, empty, not-found, error + cause + next step; fetch/save/list failures apart; keep old data.
- **Page files:** separate CSS/JS; no inline `<style>`, `style=""`, `<script>`. Theme vars only, controls shown at rest, fit 280 px.
- **Update:** old data opens; cache has shape number; no old `ETag` for old shape.
- **Tool (`kagan.json`):** `{"name":"add_item","description":"...","input":"schemas/add_item.json","scope":"all"}`; `input` is a JSON Schema file.

## Runtime rules (kg-script)

- **Entry:** ES module; default export ignored. Top-level `await` loop on `kagan/jobs` (`next`/`reply`/`fail`); 5 s sync load, 50 ms slice, 64 MiB, 1 MiB stack; heavy work `process.run`/`powers.sidecar`.
- **I/O:** refused `node:*`, `buffer`, `zlib`, `net`, `path`, `url`, `websocket`; no `Buffer`; `process.env` empty; `process.dataDir` is data folder. `fetch`: `powers.fetch` grants only (HTTPS 443 or `http://127.0.0.1:<port>`, 8 MiB, 30 s). `fs/promises`: reads in roots, writes only `dataDir`, symlinks refused; `localStorage` sync JSON 1 MiB.
- **Pages:** HTML on `kagan-plugin://<id>/`; CSP blocks frames/forms; no powers. `window.kagan.post`/`request` → `page` jobs; `kagan/panel` `post`/`load`; `.kagan-*` classes (`references/ui-controls.md`). `kg ui` refs `<panel-node-id>/<n>`; mutating page verbs are refused, `kg ui snapshot` and `kg surface snapshot` read the page.
- **Old UI keys:** manifests naming `"view"`, `ui.overlay`, string `ui.settings`, `replaces` or `store` are refused as unknown keys; a `gpui-*` import fails load.

Keep secrets in script; use `textContent`. `openNewThread({ projectId? })`; sends get host-stamped `origin`. `environment(id)` in `kagan/threads` takes `thread.environmentId`, not `thread.id`; `threads.list({ before })` compares `createdAt`, not `updatedAt`.
