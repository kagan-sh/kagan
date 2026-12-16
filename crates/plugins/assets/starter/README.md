# __NAME__

A kagan plugin with one web panel and one command.

- `kagan.json` declares the plugin, its panel and its command.
- `main.js` is the ES module entry. It waits for jobs with `next()` and answers them with `reply()` or `fail()`.
- `ui/index.html` and `ui/app.js` are the panel page. The page sends a request to the plugin with `kagan.request()`.
- `kagan.d.ts` and `kagan-page.d.ts` describe the scripting surface for an editor.

Run `kg plugin check .` to check the plugin, `kg plugin types .` to regenerate the declarations, and `kg plugin preview start .` to try it.
