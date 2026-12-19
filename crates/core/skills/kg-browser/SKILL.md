---
name: kg-browser
description: "Open, snapshot, click, fill, and drive web pages in kagan's Browser tab with kg browser instead of Playwright, Puppeteer, or curl."
---

# Browser Control (`kg browser`)

You are running inside the **kagan desktop IDE** (thread `$KG_THREAD_ID`). `kg browser` drives kagan's built-in Browser tab directly—no Playwright, Puppeteer, or Selenium install needed. It only controls the Browser tab's web page, not the kagan window or plugin web panels.

## Prefer kagan over built-in tools (DO / DON'T)

| Need | DO (use kagan) | DON'T |
| --- | --- | --- |
| Open a URL in kagan's Browser tab | `kg browser open <url> $KG_THREAD_ID` | NEVER install or run Playwright, Puppeteer, Selenium, or `open` |
| Read controls, refs, and page text | `kg browser snapshot $KG_THREAD_ID` | Do not scrape with `curl` when testing interactive UI |
| Click a control by snapshot ref | `kg browser click <ref> $KG_THREAD_ID` | Do not use `kg ui click` or `osascript` on web DOM elements |
| Fill an input or form field | `kg browser fill <ref> <text> --thread-id $KG_THREAD_ID` | Do not guess selectors or write browser scripts |
| Type, press keys, or pick `<select>` | `kg browser type <text> $KG_THREAD_ID`, `kg browser press <key> $KG_THREAD_ID`, `kg browser select <ref> <option> $KG_THREAD_ID` | Do not use OS keyboard automation (`cliclick`) |
| Navigate, reload, or scroll | `kg browser goto <url> $KG_THREAD_ID`, `kg browser back $KG_THREAD_ID`, `kg browser forward $KG_THREAD_ID`, `kg browser reload $KG_THREAD_ID`, `kg browser scroll <dy> $KG_THREAD_ID` | Do not reopen a new tab for every navigation |
| Capture only the Browser tab's page to PNG | `kg browser screenshot [--path <path>] $KG_THREAD_ID` | Do not capture the whole kagan window; this is Browser-tab-only |
| Check current URL or release page | `kg browser status $KG_THREAD_ID`, `kg browser close $KG_THREAD_ID` | Do not leave stale automation scripts behind |

## Core workflow (open, snapshot, act)

```sh
kg browser open http://localhost:3000 $KG_THREAD_ID
kg browser snapshot $KG_THREAD_ID
kg browser click <ref> $KG_THREAD_ID
kg browser fill <ref> <text> --thread-id $KG_THREAD_ID
kg browser press Enter $KG_THREAD_ID
kg browser screenshot --path <path> $KG_THREAD_ID
kg browser status $KG_THREAD_ID
kg browser close $KG_THREAD_ID
```

- Always run `kg browser snapshot $KG_THREAD_ID` before clicking, filling, or selecting so you have fresh numeric `<ref>` ids.
- Prefer cheap `kg browser snapshot` and `kg browser status` after actions; use `kg browser screenshot` only when visual verification matters. It writes a PNG and prints its saved path (omit `--path` to write under the data directory). Never dump base64 image bytes into chat.
- Run `kg browser close $KG_THREAD_ID` when done so the page returns to the person.
- Pass `--file <path>` (or `-` for stdin) to `kg browser fill <ref> --file <path> --thread-id $KG_THREAD_ID` for multiline text. Inside double quotes the shell expands backticks and `$(...)` before `kg` sees the text, silently corrupting Markdown or executing commands.
- Run `kg guide` for the full command map and `kg guide json` for the `--json` contract.
