---
name: kg-browser
description: "Open, snapshot, click, hover, fill, wait, inspect console and evaluate on web pages in kagan's Browser tab with kg browser instead of Playwright, Puppeteer, or curl."
---

# Browser Control (`kg browser`)

You are running inside the **kagan desktop IDE** (thread `$KG_THREAD_ID`). `kg browser` drives kagan's built-in Browser tab directly—no Playwright, Puppeteer, or Selenium install needed. Use it by default; if the person explicitly asks for their own/system browser (e.g. Chrome or Safari), use that instead. It only controls the Browser tab's web page, not the kagan window or plugin web panels.

## Prefer kagan over built-in tools (DO / DON'T)

| Need | DO (use kagan) | DON'T |
| --- | --- | --- |
| Open a URL in kagan's Browser tab | `kg browser open <url> $KG_THREAD_ID` | Do not use Playwright, Puppeteer, Selenium, or `open` unless the person explicitly asks for their own/system browser |
| Read controls, refs, and page text | `kg browser snapshot $KG_THREAD_ID` | Do not scrape with `curl` when testing interactive UI |
| Click a control by snapshot ref | `kg browser click <ref> $KG_THREAD_ID` | Do not use `kg ui click` or `osascript` on web DOM elements |
| Open a hover menu or tooltip | `kg browser hover <ref> $KG_THREAD_ID` | Do not use OS pointer automation |
| Fill an input or form field | `kg browser fill <ref> <text> --thread-id $KG_THREAD_ID` | Do not guess selectors or write browser scripts |
| Type, press keys, or pick `<select>` | `kg browser type <text> $KG_THREAD_ID`, `kg browser press <key> $KG_THREAD_ID`, `kg browser select <ref> <option> $KG_THREAD_ID` | Do not use OS keyboard automation (`cliclick`) |
| Navigate, reload, or scroll | `kg browser goto <url> $KG_THREAD_ID`, `kg browser back $KG_THREAD_ID`, `kg browser forward $KG_THREAD_ID`, `kg browser reload $KG_THREAD_ID`, `kg browser scroll <dy> $KG_THREAD_ID` | Do not reopen a new tab for every navigation |
| Wait for text, an element, or load completion | `kg browser wait --text <substr> $KG_THREAD_ID`, `kg browser wait --selector <css> $KG_THREAD_ID`, `kg browser wait --timeout-ms <ms> $KG_THREAD_ID` | Do not sleep or poll the app in a loop |
| Read or clear captured console entries | `kg browser console $KG_THREAD_ID`, `kg browser console --clear $KG_THREAD_ID` | Do not attach a debugger or inject logging just to read errors |
| Evaluate a JavaScript expression | `kg browser eval <js> $KG_THREAD_ID` | Do not use Playwright to run a one-off expression |
| List, open, switch, or close Browser tabs | `kg browser tabs $KG_THREAD_ID`, `kg browser tab-new [--url <url>] $KG_THREAD_ID`, `kg browser tab-select <id> $KG_THREAD_ID`, `kg browser tab-close [--tab <id>] $KG_THREAD_ID` | Do not guess tab ids or use OS window shortcuts |
| Capture only the Browser tab's page to PNG | `kg browser screenshot [--path <path>] $KG_THREAD_ID` | Do not capture the whole kagan window; this is Browser-tab-only |
| Check current URL or release page | `kg browser status $KG_THREAD_ID`, `kg browser close $KG_THREAD_ID` | Do not leave stale automation scripts behind |

## Core workflow (open, snapshot, act)

```sh
kg browser open http://localhost:3000 $KG_THREAD_ID
kg browser snapshot $KG_THREAD_ID
kg browser click <ref> $KG_THREAD_ID
kg browser hover <ref> $KG_THREAD_ID
kg browser fill <ref> <text> --thread-id $KG_THREAD_ID
kg browser press Enter $KG_THREAD_ID
kg browser wait --text <substr> --timeout-ms 5000 $KG_THREAD_ID
kg browser console --clear $KG_THREAD_ID
kg browser eval "document.title" $KG_THREAD_ID
kg browser screenshot --path <path> $KG_THREAD_ID
kg browser tabs $KG_THREAD_ID
kg browser tab-new --url http://localhost:3000 $KG_THREAD_ID
kg browser tab-select <tab-id> $KG_THREAD_ID
kg browser status $KG_THREAD_ID
kg browser close $KG_THREAD_ID
```

- Always run a fresh `kg browser snapshot $KG_THREAD_ID` before clicking, filling, or selecting—and again after any navigation or DOM change. Never reuse stale numeric `<ref>` ids.
- Pass `--tab <id>` to target a specific tab on any page action (`snapshot`, `click`, `hover`, `fill`, `goto`, `wait`, `console`, `eval`, `screenshot`, etc.). Clicked HTTP/HTTPS links in chat open in the Browser tab by default (`chat-links-browser` preference).
- Each thread has its own independent Browser session with its own tabs, console buffer, and page; your `$KG_THREAD_ID` commands never affect another thread's browser. `kg browser tabs $KG_THREAD_ID` lists only this thread's tabs.
- `kg browser wait` waits for `--text <substr>` in visible page text, `--selector <css>` to match, both when both are given, or load completion and two animation frames when neither is given; it defaults to 10,000 ms and caps at 30,000 ms. `kg browser console [--clear]` reads the page's bounded console/error ring buffer (navigation starts a fresh buffer). `kg browser eval <js> $KG_THREAD_ID` returns the expression's JSON result (up to 64 KiB) or a clean error when it throws.
- Prefer cheap `kg browser snapshot` and `kg browser status` after actions; use `kg browser screenshot` only when visual verification matters. It writes a PNG and prints its saved path (omit `--path` to write under the data directory). Never dump base64 image bytes into chat.
- Run `kg browser close $KG_THREAD_ID` when done so the page returns to the person.
- Pass `--file <path>` (or `-` for stdin) to `kg browser fill <ref> --file <path> --thread-id $KG_THREAD_ID` for multiline text. Inside double quotes the shell expands backticks and `$(...)` before `kg` sees the text, silently corrupting Markdown or executing commands.
- Run `kg guide` for the full command map and `kg guide json` for the `--json` contract.
