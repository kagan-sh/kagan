## Sub-features

- Browser right-panel tab, address field, navigation (Back, Forward, Reload), Clear browser data, Open in external browser.
- Multi-tab strip: add (`+`), select, close, titles/hostnames, per-thread sessions.
- Agent-driven mode: `kg browser open/goto/...`, `Driven by <thread>`, Take back page, 30-minute idle end.
- Page snapshot controls/refs, fixed action scripts, console buffer, wait, eval, screenshot.
- Passkey capability banner and page privacy/URL rules.
- Plugin browser area uses the same page.

## How to get to it (user POV)

- Open a thread, open the right sidebar (`right-sidebar-toggle`), `+` (`right-tab-add`) → Browser (`right-add-browser`), type an address, press Enter.
- Use the tab strip's `+` for another tab, click a hostname tab, and close with its close button.
- A person's browser page is hidden when the tab is not shown, kept per thread; closing the last tab resets to the empty hint `Type an address and press Enter.`.

## Driving it with kg ui / kg browser

- Create a thread and call `kg browser open <url> <thread>` with `KG_THREAD_ID` set to drive it; wait for the title/status with `kg browser status --json`.
- Read controls with `kg browser snapshot --json` (or `--diff` for a compact delta), act by ref with `click/fill/press/select/scroll`, and wait with `kg browser wait --text/--selector`.
- For a local page, serve a small HTTP fixture on `127.0.0.1`; `kg browser console` reads console entries, `kg browser screenshot` captures page pixels on macOS, and `kg ui click right-tab-close-browser` closes the tab.
- For the person path, click/add the Browser tab, type the address, and wait for `browser-page` plus the take-back/address controls.

## Gotchas

- `file://` and non-http(s) URLs are refused; use a loopback HTTP server for fixtures.
- Offscreen screenshots omit native webview pixels; `scripts/browser.sh` checks pixels through the page engine or Xvfb, and smoke scenes report the pixel skip.
- An agent drive ends after 30 idle minutes, on Take back page, close, tab close, or quit; refs are valid only until navigation or the next snapshot.
- `kg ui` does not drive Browser page refs; use `kg browser` for page verbs and `kg ui` for host chrome.
- macOS/Windows/Linux page engines differ on dialogs and native WebAuthn; do not infer another platform's behaviour from one host.
