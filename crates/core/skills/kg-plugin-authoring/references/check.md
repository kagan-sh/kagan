# Types and check

`kg plugin types [path]` writes two declaration files for the running kagan: `kagan.d.ts` (every `kagan/*` module and the standard modules and globals of the script runtime) and `kagan-page.d.ts` (`window.kagan.post`/`request` and the page `kagan` event). `kg plugin new` writes both; rerun `kg plugin types <path>` after upgrading kagan or before calling a new host function. The starter's `jsconfig.json` enables `checkJs`, so a plugin can run `tsc --noEmit --checkJs`.

`kg plugin check [path]` (default `.`) reads the plugin without running any script:

- It refuses an invalid manifest (unknown key such as `view`, `ui.overlay`, `replaces` or `store`, bad setting, bad powers, bad theme file, missing skill `SKILL.md`, tool input file that is missing or not a JSON object), a missing or unreadable panel `web` HTML file, and a manifest whose `kagan` floor this build does not meet.
- It warns (not fails) when a panel's served HTML contains an `<iframe>` or `<form>`; kagan's page policy blocks both.

It does not parse or run JavaScript and does not catch runtime failures: a syntax error, a missing relative import, an unknown or refused standard module (`node:*`, `buffer`, `zlib`, `net`, `path`, `url`, `websocket`), a `gpui-*` import, a bad `page` message or a host call outside the granted areas fails when the plugin loads or runs. Use `kg plugin logs <id>`, `kg ui snapshot` and `kg surface snapshot` to see those.
