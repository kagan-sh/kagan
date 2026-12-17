# Types and check

`kg plugin types [path]` writes two declaration files for the running kagan: `kagan.d.ts` (every `kagan/*` module and the standard modules and globals of the script runtime) and `kagan-page.d.ts` (`window.kagan.post`/`request` and the page `kagan` event). `kg plugin new` writes both; rerun `kg plugin types <path>` after upgrading kagan or before calling a new host function. The starter's `jsconfig.json` enables `checkJs`, so a plugin can run `tsc --noEmit --checkJs`.

`kg plugin check [path]` (default `.`) reads the plugin without running any script:

- It refuses an outdated manifest with each named reason: a panel `view`, `ui.overlay`, a string `ui.settings`, or a `kagan` floor before `0.27.0` (each ends with `Made for kagan's old plugin UI. Update it to a version for kagan 0.27.0 or later.`).
- It refuses an invalid manifest (unknown key, bad setting or tool schema, bad powers, bad theme file, missing skill `SKILL.md`) and a missing or unreadable panel `web` HTML file.
- It refuses a JavaScript syntax error in the entry module.
- It scans every `.js` file under the plugin folder (hidden folders and `node_modules` skipped) and refuses an import of a `gpui-*` module with the outdated-plugin sentence, and a `kagan/*` import or namespace read of a host export that does not exist. Type-only imports are skipped.
- It warns (not fails) when a panel's served HTML contains an `<iframe>` or `<form>`; kagan's page policy blocks both.

It does not catch runtime failures: an unknown or refused standard module (`node:*`, `buffer`, `zlib`, `net`, `url`, `websocket`), a missing relative import, a bad `page` message or a host call outside the granted areas fails when the plugin loads or runs. Use `kg plugin preview start <path>`, `kg plugin logs <id>` and `kg ui snapshot` to see those.
