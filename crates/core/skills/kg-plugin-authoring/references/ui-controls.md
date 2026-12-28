# Web panels, page bridge and theme

A plugin's UI is HTML, CSS and JavaScript pages served from the plugin folder. There is no native view API, component catalog or overlay, and the script draws no UI itself. Declare each panel in `kagan.json` under `ui.panels`:

```json
{ "id": "board", "title": "Board", "web": "ui/board.html", "placement": "center" }
```

Fields: `id`, `title`, `web` (the only body; an `.html` path inside the plugin, no absolute path, `..`, `\` or `__kagan` segment), `placement` (`left`, `center` or `right`; `bottom` is refused), and optional `follows: "thread"` (tracks the shown thread through `host.onContextChanged()`). `replaces`, `store`, `ui.overlay`, `ui.panels[].view` and string `ui.settings` are unknown keys and refused. `kg plugin check` warns on `<iframe>` and `<form>`; CSP blocks both.

A page is served on `kagan-plugin://<plugin-id>/`, readable only inside the plugin folder: `..` and symlinks are refused and each file caps at 8 MiB. CSP is `default-src 'none'`, scripts/styles/fonts from `'self'`, images from `'self'` and `data:`, `connect-src` of `'self'` plus the plugin's granted fetch hosts, and no frames, objects, forms, `<base>`, popups, downloads, file pickers, camera or microphone. The page holds no kagan powers: every kagan call goes through its plugin's job loop and granted areas. A page message requires the loaded plugin; otherwise it fails with `plugin <id> is not loaded`. Pages are private by default.

## Page bridge

- `window.kagan.post(message)` sends one JSON value (at most 1 MiB) to the plugin as a `page` job `{ panelId, message }`; its reply is ignored. A value that is not JSON or is over the cap is not sent.
- `window.kagan.request(message)` returns a Promise of the job's reply (`reply(job.id, value)`), at most 1 MiB of JSON. It rejects with the `fail(job.id, message)` reason, after the `page` job's 10 s timeout, on a non-JSON or over-cap value, or when the page already has 64 requests in flight.
- The plugin pushes JSON to the page with `post(panelId, message)` from `kagan/panel`; the page hears the `kagan` event on `window` (`event.detail` is the value, at most 1 MiB). It reaches a page that is hidden but still loaded, and rejects for a closed or evicted panel or one that is not a web panel. The same module's `load(panelId, url)` shows a granted `http`/`https` address whose scheme, host and port match one of the plugin's `powers.fetch` entries exactly (a loopback address must use `127.0.0.1`; a `localhost` grant is stored as `127.0.0.1`); `load(panelId, null)` returns to the panel's own HTML. Navigation away from the plugin origin and granted addresses is refused. A panel loaded from a web address has no kagan bridge (its page messages are refused) and is snapshot-only for `kg ui`. A closed panel drops its page; visible pages are never dropped, and when four plugin pages are live the oldest-shown hidden page is evicted and reloads from its HTML when shown again, so keep state in the plugin data folder or `localStorage` and call `load` again when needed.

## Theme

Link `/__kagan/theme.css` (the bridge adds `<link id="kagan-theme">` when that element is missing). It is generated from the live Workbench theme and updates on a theme change. It provides `--bg`, `--surface`, `--raised`, `--hover`, `--ink`, `--muted`, `--line`, `--accent`, `--action`, `--action-ink`, `--focus`, `--needs`, `--failed`, `--added`, `--working`, `--selection`, `--input`, `--font-ui`, `--font-mono`, `--space-xs` to `--space-xxl`, `--radius-xs` to `--radius-lg`, `--text-caption`, `--text-small`, `--text-body`, `--text-title`, `--text-display`, `--text-mono`, `--row`, `--control`, and `color-scheme`. `host.theme()` returns the same values as colors and `cssVars`.

Use standard HTML controls with stable `id` values and these classes: `.kagan-button` (add `.primary` for the commit fill; give a long label a `title`), `.kagan-card`, `.kagan-row`, `.kagan-field`, `.kagan-chip`, `.kagan-empty`, `.kagan-menu` (a positioned list) with `.kagan-menu-item` rows (`[disabled]` or `aria-disabled="true"` is muted and inert), `.kagan-select`, `.kagan-status` with `data-status` of `idle`, `starting`, `active`, `stopping`, `error` or `pending` (draws the sidebar state mark before its text), and `.kagan-markdown` (styles only; the page renders its own Markdown). Bundled marks are served at `/__kagan/marks/` as `seal-working.svg`, `seal-failed.svg`, `seal-ended.svg`, `run.svg`, `run-failed.svg` and `next.svg`. A page may `fetch` its granted hosts itself.
## `kg ui` on pages

`kg ui snapshot` reports the panel as a document named by its title, with its controls and refs `<panel-node-id>/<n>` (role, name, value, disabled, focus). Mutating page verbs (`kg ui click|fill|press|select|scroll|drag` on those refs, and `kg surface click|fill|type|press|select|scroll <plugin> <panel>`) are refused with `web panel actions are allowed only in a plugin preview window; snapshot works in any window`; `kg surface snapshot` runs anywhere, and `kg ui type` and `kg ui key` still go to the window's focus. A page loaded from a web address is snapshot-only. Pages hold no powers, and every approval stays a native host card that synthetic input cannot answer.

The page never sees a secret: read `settings()` in the script and reply with only what the page needs. Escape the keys with `textContent`, never `innerHTML`, for agent or thread text. Keep dialogs, forms and popups out of pages. Read `references/manifest.md` for panel declarations and status. Working examples: `examples/plugins/web-panel`, `panel` and `status`.
