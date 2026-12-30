## Sub-features

- Journeys that cross several surfaces and must settle each surface before the next: thread → chat → review changes → review → send back to thread; thread → Browser tab → page control → take back; chat prototype → Preview → Run scripts; plugin panel → settings → plugin command; theme change → all open surfaces.
- Shared state across surfaces: shown thread, sidebar/right drawer state, persisted preferences, focus/keyboard handoff, toasts, and window resizing.
- Cleanup across surfaces: closing panels/tabs, stopping threads, quitting the app, and isolated temp data.

## How to get to it (user POV)

- A person starts from the sidebar, opens a thread, switches to Chat/Terminal/Changes/Browser/Preview, changes a setting or theme, and expects every visible surface to agree.
- The same thread selection and right-panel tabs follow the person across center pages that declare `follows: "thread"`; other center pages hide the drawer until the thread returns.
- Settings is a center page; closing it returns to the previous thread view with focus restored where the person left it.

## Driving it with kg ui / kg browser

- Use one isolated app/data dir for the whole journey; keep a running `kg ui snapshot --json` after each surface change and assert both the new surface and the previous surface's settled state (hidden/disabled/cleared as contracted).
- For chat → review, build a temp git repo, run a stand-in chat with a reply, hover/click the diff's Open in review, verify the review file/hunks, then send a review comment and read the thread events/messages back.
- For Browser → thread, open the Browser page through `kg browser open`, act on a page control via `kg browser`, click Take back page or close the tab, and verify the page/ref state and tab strip settle; `scripts/browser.sh` is the reference agent-driven journey.
- Verify persistence at the end by quitting and reopening the isolated app on the same `KG_DATA_DIR`/`KG_SOCKET`, then reading back the state.

## Gotchas

- Each surface has different wait conditions; do not reuse a stale snapshot from before the surface changed. Re-snapshot after every click/navigation.
- A center page with `follows: "thread"` keeps right tabs; one without hides them — assert the contract instead of assuming the drawer stays.
- Native webview pixels (Browser, prototype, plugin panels) are omitted from offscreen GPUI captures; name that boundary and use the page-engine or platform check when pixels are the claim.
- Person-only approvals, OS drag/drop, native menus, and real provider auth remain manual even inside a multi-surface journey.
- Cleanup is part of the journey: no orphan HTTP server, child program, or visible window may remain; verify the isolated app exited and keep the failure-context/temp path when it did not.
