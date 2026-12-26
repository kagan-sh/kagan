# Grilling and prototyping a new plugin

## When to use, when to skip

Use by default for an open-ended new plugin request from a person: the goal is broad, the surface or workflow is not fixed, or UI choices are still open. Skip when the person gives a full spec, asks for a fix to an existing plugin, or makes a non-interactive/one-shot request.

## Phase 1 — Grill the design tree (`thread_ask`)

Map every open product/UI decision as a design tree before building:

- **Surface:** left panel, right panel, center page, header/menu toggle, or chat slot (see `references/manifest.md`, `references/ui-controls.md`, `references/chat.md`).
- **Core workflow:** the main job-to-be-done, the first screen, the primary action, and the empty/loading/error/not-found states.
- **Data and powers:** what data it reads and writes and where it lives, the smallest powers needed in `kagan.json`, and whether it needs commands, tools, CLI commands, events, schedules, status, or exports.
- **Key interactions:** inputs, keyboard, updates, sync, approvals, and behavior across threads and projects.

Find facts yourself first: read the workspace files the plugin will touch, `kagan.d.ts` and `kagan-page.d.ts` (regenerate with `kg plugin types <path>`), existing plugins under `examples/plugins` in the kagan repo (may not exist in another project), and `references/`. Never ask the person for a fact you can check.

Ask design decisions interactively with kagan's `thread_ask` MCP tool (or `kg thread ask` CLI):

- Keep each question to one decision or a small related group.
- Give concise options, put the recommended option first and mark it `(recommended)`, and use a short description for trade-offs.
- Set `other: true` on `thread_ask` (or pass `--other` to `kg thread ask`) so the person can type their own answer.
- Each answer reshapes the remaining tree: follow up on what it reveals, drop what it settles, and never ask about anything already decided. Stop once no open design choices remain.

Example MCP call:

```json
{
  "title": "Where should the board live?",
  "options": [
    { "id": "left", "label": "Left panel (recommended)", "description": "Always beside the thread list; fits one tool." },
    { "id": "right", "label": "Right tab", "description": "Closable tab opened on demand." }
  ],
  "other": true
}
```

CLI equivalent: `kg thread ask <id> <title> --option <id=label> --option <id=label> --other`.

Only if `thread_ask` is unavailable, fall back to plain numbered chat rounds, still with the recommended option first.

## Phase 2 — Prototype 2–3 UI variants

Before writing real persistence, powers, or full `main.js` logic, scaffold **2–3 structurally different UI variants** in the plugin's `ui/` page. They must differ in layout, information hierarchy, and primary affordance — not just color tweaks or three similar card grids.

Back every variant with realistic in-memory stub data (fixed sample rows in `ui/app.js` or a fixture module): no persistence, minimal powers (often `powers: {}`), and skip polish and tests for now.

Mount a small fixed bottom-centre floating variant switcher pill over the page: a `←` button, a `Variant A: <short name>` label, and a `→` button. Bind `←`/`→` keyboard shortcuts too, ignoring them while `<input>`, `<textarea>`, or `[contenteditable]` is focused. Style the pill so it is clearly temporary — visually distinct from the plugin's own UI and `.kagan-*` chrome (for example, a dashed outline and a "prototype" cue). Keep the switcher in separate CSS/JS files, since inline `<style>` and `<script>` are blocked.

`kg plugin preview start <path>` runs a hidden (offscreen) kagan for your own checks, not one the person can see. Start it first, prefix `kg ui`/`kg ui screenshot` with its `KG_DATA_DIR`/`KG_SOCKET`, and verify every variant in light and dark mode at the 280 px panel width so nothing is clipped or broken; stop it with `kg plugin preview stop <id>`.

Then run `kg plugin install <path>` (the person approves it once; stub data needs minimal or no powers) so they can open the panel/page and flip through the 2–3 variants live in their own kagan window with the floating switcher pill. That window has kagan's real chrome: `.kagan-*` classes, theme variables, light/dark mode, and the 280 px panel width.

Ask the person's pick with `thread_ask` / `kg thread ask`, with `other: true` enabled so they can combine pieces (for example "header from B with list from A"). Offer each variant by name as an option, recommended first. If they ask for tweaks, update the prototype, reload it with `kg plugin reload <id>`, and ask again.

## Phase 3 — Build the real plugin and strip the prototype

Before finishing, remove the floating switcher pill, the losing variants, and all stub data completely. Never ship prototype switcher code, hidden variant branches, or fake sample rows.

Implement the chosen design cleanly:

- Real `main.js` script logic and persistence: job loop, page jobs, state, updates, and only the minimal powers the chosen design needs.
- `.kagan-*` classes and theme variables, fitting 280 px in light and dark mode, with loading, empty, not-found, and error states.
- Run `kg plugin check <path>`, re-preview with `kg plugin preview start <path>`, exercise the real interactions, add tests, and stop the preview with `kg plugin preview stop <id>`.
- Run `kg plugin reload <id>` so the person's installed plugin becomes the real one without the prototype switcher or stub data (they approve any new powers); if they drop the idea, remove it with `kg plugin remove <id>`.
