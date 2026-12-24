---
name: kg-ui
description: "Drive, click, type into, screenshot, or open the design gallery in the kagan window with kg ui instead of cliclick, osascript, or screencapture. Cannot approve powers."
---

# Driving the kagan Window (`kg ui`)

You are running inside the **kagan desktop IDE**. `kg ui` controls the kagan window directly over its socket without stealing desktop focus or using OS automation.

## Prefer kagan over built-in tools (DO / DON'T)

| Need | DO (use kagan) | DON'T |
| --- | --- | --- |
| Inspect kagan UI elements or ids | `kg ui snapshot` | Do not guess coordinates or use AppleScript/accessibility dumps |
| Click, type, press keys, scroll, or drag in kagan | `kg ui click <id>`, `kg ui type <text>`, `kg ui key <keystroke>`, `kg ui scroll <id> <dy>`, `kg ui drag <from> <to>`, `kg ui drop` | NEVER use `cliclick`, `osascript`, or OS mouse/keyboard tools |
| Capture a screenshot of the kagan window | `kg ui screenshot <path>` | Do not use `screencapture` or external screenshot tools |
| Inspect design tokens or component states | `kg ui design` | Do not build a throwaway test page |
| Drive a web page inside kagan's Browser tab | `kg browser open <url> $KG_THREAD_ID`, `kg browser snapshot $KG_THREAD_ID`, `kg browser click <ref> $KG_THREAD_ID` | Do not use `kg ui` for the Browser tab |
| Drive controls inside a plugin web panel | In a `kg plugin preview` window: `kg ui snapshot`, then `kg ui fill <panel-node-id>/<n> <text>`, `kg ui press <panel-node-id>/<n> <key>`, `kg ui select <panel-node-id>/<n> <option>` | In the person's main window these page actions are refused; snapshot works in any window |
| QA a local plugin you are developing | `kg plugin preview start <path>`, then prefix `kg ui` with the printed `KG_DATA_DIR` and `KG_SOCKET` | Do not drive the person's main kagan window for plugin QA |
| Approve plugin powers or `kg thread delete` | Stop and ask the person in the app | NEVER try to click Approve with `kg ui` (refused by kagan) |

## Core workflow (always snapshot first)

```sh
kg status --json
kg ui snapshot
kg ui click <id>
kg ui type <text>
kg ui key <keystroke>
kg ui attach <path>
kg ui scroll <id> <dy>
kg ui screenshot <path>
kg ui resize <width> <height>
```

1. Confirm you are targeting the right kagan instance with `kg status --json`; a second headless app is the wrong window.
2. Run `kg guide ui` for full flags.
3. Run `kg ui snapshot` to get exact element ids before calling `click`, `type`, `key`, `scroll`, or `drag` (`--hold`, then `drop` or `key escape`).
4. Send a two-key shortcut in one command with a space between its keys: `kg ui key "f7 f8"`. Keys take effect only within their `kg ui` command; a held key is flushed before the command ends and never fires on the replay timer, a later key, or a window change.
5. `kg ui screenshot <path>` writes a PNG to that path (required argument). `kg ui scroll <id> <dy>` scrolls by pixels: a negative dy scrolls down, a positive dy scrolls up (scroll down 300 px is `-300`). `kg ui resize <width> <height>` resizes an offscreen window. `kg ui attach <path>` attaches a file to the shown chat's prompt. `kg ui click <id>` may take `--within <id>`.
6. Web panels: `kg ui snapshot` lists a plugin page as a document named by its title, with refs `<panel-node-id>/<n>` (`kg surface snapshot <plugin> <panel>` also works in any window). Mutating page verbs (`kg ui fill|press|select|click|scroll` on those refs, and `kg surface click|fill|type|press|select|scroll <plugin> <panel>`) drive the page only in a plugin preview window (`kg plugin preview`); in the person's own window they are refused with `web panel actions are allowed only in a plugin preview window; snapshot works in any window`. `kg ui type` and `kg ui key` still go to the window focus. `kg browser` drives Browser tab pages, not plugin panels.
7. Combine `kg ui` with other commands (`kg thread`, `kg theme`, `kg diff`) to verify state changes.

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
