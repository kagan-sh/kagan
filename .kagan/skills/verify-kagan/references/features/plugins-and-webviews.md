## Sub-features

- Plugin shelf/rail, plugin list (`Plugins`), enable/disable, safe mode, install/update/remove, approved powers, plugin logs.
- Plugin pages and surfaces: left tool, center page, right tab, footer popover, `follows: "thread"`.
- Web panel bridge: `window.kagan.post/request`, `kagan/panel` post/load, theme CSS/marks, host messages.
- `kg surface list/open/close/snapshot`, `kg surface` page actions in preview, `kg ui` page snapshot refs.
- Plugin settings pages (`settings: true` rows and plugin config), plugin commands, plugin status items, plugin skills/tools.
- Unexpected page stop/failure/retry notes and page eviction rules.

## How to get to it (user POV)

- Open Settings → Plugins (`settings open` then the Plugins section, or the sidebar `Plugins` door) to see installed/suggested plugins, powers, enable switches, and settings pages.
- Open a plugin surface from the Plugins shelf, the right tab `+` menu, or a plugin command/`kg surface open <plugin> <id>`.
- Interact with the page's controls; a panel loaded from its own origin uses the plugin bridge and host-drawn frame title.

## Driving it with kg ui / kg browser

- Install a local plugin fixture or seed an isolated app DB only for a scene that says it is testing seed data; `examples/plugins/schedule` and the `settings-plugin` smoke scene show the shape.
- Use `kg surface list --json` then `kg surface open <plugin> <id>`; wait for the surface row `visible`/open state and the panel node.
- Read pages with `kg surface snapshot <plugin> <id> --json` (or `kg ui snapshot` for the embedded refs `<panel-node-id>/<n>`); drive page actions only where the panel is a preview surface, otherwise treat them as refused/read-only and use `kg browser` for the Browser area.
- Check plugin logs with `kg plugin logs <id>` (and Settings → Plugins) after a failure; verify enable/disable/safe-mode changes through the UI and read back `kg plugin list`.

## Gotchas

- A web panel's page is private and holds no kagan powers; its bridge goes to the plugin's job loop. Missing plugin bridge/unknown message can surface as a panel note instead of a thrown host error.
- Mutating page verbs are refused outside plugin preview windows with the fixed `web panel actions are allowed only in a plugin preview window` message; do not treat that refusal as a bug in the page.
- A page loaded from an http(s) address is snapshot-only and drops host messages.
- Installing/updating/removing plugins and growing powers needs the person's approval; synthetic input cannot answer it. Never claim approval was exercised by a headless run.
- Offscreen captures omit native webview pixels; a panel's layout can be proven while its painted pixels still need the webview capture boundary.
