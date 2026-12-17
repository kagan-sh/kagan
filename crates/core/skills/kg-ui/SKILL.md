---
name: kg-ui
description: "Drive, click, type into, or screenshot the kagan window with kg ui instead of cliclick, osascript, or screencapture. Cannot approve powers."
---

# Driving the kagan Window (`kg ui`)

You are running inside the **kagan desktop IDE**. `kg ui` controls the kagan window directly over its socket without stealing desktop focus or using OS automation.

## Prefer kagan over built-in tools (DO / DON'T)

| Need | DO (use kagan) | DON'T |
| --- | --- | --- |
| Inspect kagan UI elements or ids | `kg ui snapshot` | Do not guess coordinates or use AppleScript/accessibility dumps |
| Click, type, press keys, scroll, or drag in kagan | `kg ui click`, `kg ui type`, `kg ui key`, `kg ui scroll`, `kg ui drag`, `kg ui drop` | NEVER use `cliclick`, `osascript`, or OS mouse/keyboard tools |
| Capture a screenshot of the kagan window | `kg ui screenshot` | Do not use `screencapture` or external screenshot tools |
| Inspect design tokens or component states | `kg ui design` | Do not build a throwaway test page |
| Drive a web page inside kagan's Browser tab | `kg browser open <url> $KG_THREAD_ID`, `kg browser snapshot $KG_THREAD_ID`, `kg browser click <ref> $KG_THREAD_ID` | Do not use `kg ui` to poke web DOM controls |
| QA a local plugin you are developing | `kg plugin preview start <path>`, then prefix `kg ui` with the printed `KG_DATA_DIR` and `KG_SOCKET` | Do not drive the person's main kagan window for plugin QA |
| Approve plugin powers or `kg thread delete` | Stop and ask the person in the app | NEVER try to click Approve with `kg ui` (refused by kagan) |

## Core workflow (always snapshot first)

```sh
kg status --json
kg ui snapshot
kg ui click
kg ui type
kg ui key
kg ui screenshot
```

1. Confirm you are targeting the right kagan instance with `kg status --json`; a second headless app is the wrong window.
2. Run `kg guide ui` for full flags.
3. Run `kg ui snapshot` to get exact element ids before calling `click`, `type`, `key`, `scroll`, or `drag` (`--hold`, then `drop` or `key escape`).
4. Combine `kg ui` with other commands (`kg thread`, `kg theme`, `kg diff`) to verify state changes.

## Known control ids in a chat thread

- `chat-transcript` — message transcript
- `chat-prompt` — prompt input box
- `chat-send` — send button
- `chat-cancel` — cancel the running reply and keep the agent
- `thread-actions-trigger` — open the thread actions menu
- `thread-stop` — in the open menu while the thread runs: `Stop agent` in a chat, `Stop` in a terminal; ends the thread
- `prompt/<plugin>/<command>` — plugin prompt buttons

## Approvals rule

`kg ui` refuses person-only approvals (`person-only approvals cannot be answered with kg ui`). Only the person grants plugin powers or answers approvals in the app. A chat plugin draws; the host handles input and approvals.
