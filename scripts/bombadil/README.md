# Bombadil spec for the kanban web panels

`kanban-panels.ts` is a standalone, out-of-tree Bombadil specification for
[`dev.kagan.kanban`](https://github.com/kagan-sh/plugins)'s web panels:

- `ui/board.html`
- `ui/list.html`

It is a manual verification aid, not a Kagan crate or Cargo dependency.
Nothing in the Rust workspace or `Cargo.toml` imports Bombadil, `boa_engine`,
or `oxc`. Run it when you change the kanban plugin's page markup, state shape,
or action handling.

## Properties

| Export | Kind | Contract |
| --- | --- | --- |
| `noUncaughtConsoleErrors` | `always` | No uncaught exception and no `console.error` entry in the page. |
| `columnBadgesMatchCards` | `always` | Every `.column[data-column]` badge equals its rendered `.ticket-card` count (plus the Done column's "Show N more" hidden cards). The over-WIP `count / limit` warning is not a plain badge and is skipped. |
| `noDuplicateOpenDialogs` | `always` | At most one `.dialog` / `[role=dialog]` and one `.dialog-backdrop` are open, and they agree on whether a dialog is open. |
| `submittedTicketRendersInBacklog` | `eventually` | After the custom `submitTicket` action submits the Backlog composer, the new ticket title renders as a card in `[data-column="backlog"]` within 10 seconds. |
| `kanbanActions` | generator | Bombadil's default `clicks`, `inputs`, `scroll`, `navigation` and `waitOnce`, plus the guarded `submitTicket` custom action when the Backlog composer is on screen. |

The default error properties from `@antithesishq/bombadil/browser/defaults/properties`
are re-exported alongside the spec-specific properties.

The spec is DOM-adaptive: on `ui/list.html` there are no board columns or
composer, so `columnBadgesMatchCards` and the submit action are vacuous and
the console error / dialog invariants still apply.

## Running it against a served fixture

Plugin pages are normally served from `kagan-plugin://<plugin-id>/` inside
Kagan's webview, with a `window.kagan` request bridge supplied by the host.
Bombadil drives a normal browser tab over HTTP, so serve the plugin folder
with a fixture bridge instead:

1. Check the plugin source out at the pinned suggested-plugin commit:

   ```sh
   git clone https://github.com/kagan-sh/plugins /tmp/kanban-plugins
   git -C /tmp/kanban-plugins checkout f809f6b9ac9b99a8cde7c173ebc00a047f38fa4d
   ```

2. Serve `/tmp/kanban-plugins/plugins/kanban` on `127.0.0.1:4173` with a
   bridge script injected into each HTML page. A minimal fixture server:

   ```js
   // serve-kanban-fixture.mjs -- run with: node serve-kanban-fixture.mjs /tmp/kanban-plugins/plugins/kanban
   import { createServer } from "node:http";
   import { readFile } from "node:fs/promises";
   import { extname, join, normalize } from "node:path";

   const root = process.argv[2];
   const mime = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".svg": "image/svg+xml", ".json": "application/json" };
   const ticket = (id, number, title, stage) => {
     const stamp = Date.now();
     return {
       id, number, title, description: "", projectId: "proj_1", stage,
       stageAt: stamp, createdAt: stamp, updatedAt: stamp, threads: [], links: [],
       comments: [], blockedBy: [], blocks: [], subTickets: [], acceptanceCriteria: [],
     };
   };
   const state = {
     rev: 1, projectId: "proj_1", projects: [{ id: "proj_1", name: "Fixture" }],
     shown: ["proj_1"], repos: [], looseOpen: false, ticketId: null, ticket: null,
     error: "", note: "", prepared: null, requestedMove: null, requestedStart: null,
     busyIds: [], onScreen: [], context: { projectId: "proj_1", threadId: null },
     sidebar: { projects: [{ id: "proj_1", name: "Fixture" }], threads: [] },
     prefs: { collapsed: [], onlyNeeds: false },
     rules: { proj_1: { ageWarnDays: 3, wipLimit: null } },
     data: {
       tickets: [
         ticket("t1", 1, "Seed backlog ticket", "backlog"),
         ticket("t2", 2, "Seed review ticket", "review"),
       ],
       loose: [],
     },
   };
   function bridge() {
     return `<script>
   (function () {
     var state = ${JSON.stringify(state)};
     function clone() { return JSON.parse(JSON.stringify(state)); }
     window.kagan = {
       request: function (message) {
         if (message && message.type === "state") return Promise.resolve({ state: clone() });
         if (message && message.type === "action") {
           if (message.name === "createTicket") {
             var title = String((message.payload && message.payload.title) || "").trim();
             if (title) {
               var next = state.data.tickets.length + 1;
               var id = "t" + next + "-" + Date.now();
               state.data.tickets.push(${ticket.toString()}(id, next, title, "backlog"));
               state.rev += 1;
             }
           }
           if (message.name === "createThreadTicket") {
             var t = String((message.payload && message.payload.title) || "Thread ticket").trim();
             var n = state.data.tickets.length + 1;
             state.data.tickets.push(${ticket.toString()}("t" + n + "-" + Date.now(), n, t, "backlog"));
             state.rev += 1;
           }
           if (message.name === "setCollapsed" || message.name === "setOnlyNeeds") {
             state.prefs = state.prefs || { collapsed: [], onlyNeeds: false };
           }
           state.rev += 1;
           return Promise.resolve({ ok: true, state: clone() });
         }
         return Promise.resolve({ ok: true, state: clone() });
       },
     };
   })();
   </script>`;
   }
   createServer(async (req, res) => {
     const url = new URL(req.url, "http://127.0.0.1:4173");
     if (url.pathname === "/__kagan/theme.css") {
       res.writeHead(200, { "content-type": "text/css" });
       res.end(":root{--bg:#111;--ink:#eee;--surface:#181818;--raised:#222;--line:#333;--action:#6a8;--action-ink:#111;--focus:#6a8;--radius-xs:4px;--radius-sm:6px;--radius-md:8px;--radius-lg:12px;--space-xs:4px;--space-sm:8px;--space-md:12px;--space-lg:16px;--space-xl:24px;--space-xxl:32px;--text-caption:11px;--text-small:12px;--text-body:13px;--text-title:15px;--text-display:28px;--text-mono:12px;--font-ui:system-ui,sans-serif;--font-mono:ui-monospace,monospace;--row:32px;--control:28px}body{margin:0;background:var(--bg);color:var(--ink);font-family:var(--font-ui)}");
       return;
     }
     const relative = normalize(url.pathname).replace(/^\/+/, "");
     if (!relative || relative.startsWith("..")) { res.writeHead(404); res.end("not found"); return; }
     try {
       let body = await readFile(join(root, relative));
       if (relative.endsWith(".html")) {
         body = Buffer.from(String(body).replace("</head>", bridge() + "</head>"));
       }
       res.writeHead(200, { "content-type": mime[extname(relative)] || "application/octet-stream" });
       res.end(body);
     } catch {
       res.writeHead(404); res.end("not found");
     }
   }).listen(4173, "127.0.0.1");
   ```

   In the real bridge, `window.kagan.request` sends the JSON message to the plugin's
   job loop; the fixture only needs the `createTicket` mutation for this spec.

3. Install Bombadil and run a bounded campaign against each panel:

   ```sh
   bombadil browser test --headless --time-limit 30s --output-path /tmp/kanban-board.bin \
     http://127.0.0.1:4173/ui/board.html scripts/bombadil/kanban-panels.ts
   bombadil browser test --headless --time-limit 30s --output-path /tmp/kanban-list.bin \
     http://127.0.0.1:4173/ui/list.html scripts/bombadil/kanban-panels.ts
   ```

   Check the trace output (`bombadil browser inspect /tmp/kanban-board.bin`) to confirm
   `submittedTicketRendersInBacklog` reached its trigger and that no property was vacuous.

## Boundaries

- The spec checks the plugin's own page DOM and bridge contract, not Kagan's
  native window, webview pixel rendering, plugin installation, or approval flow.
- Kagan's `kg ui` / `kg surface` snapshot refs and `kg browser` are the in-repo
  verification path for the host side of these panels (`scripts/smoke.sh --scene
  settings-plugin`, `scripts/browser.sh`, and the project `verify-kagan` skill).
- If the plugin changes its column, badge, card, composer, or dialog markup,
  update the selectors above and the fixture state together.
