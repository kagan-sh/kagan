# Types and check

`kagan.d.ts` lists every `kagan/*` export. `kg plugin check <path>` refuses an outdated manifest (a native `"view"`, `ui.overlay`, string `ui.settings`, or a `kagan` floor before `0.27.0`), a missing web panel HTML file, an invalid manifest, and a script with a JavaScript syntax error, no default export, or a `kagan/*` import the host does not declare. It does not run the plugin.
