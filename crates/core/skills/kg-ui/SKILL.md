---
name: kg-ui
description: Drive the kagan window with kg ui to test it, click through it, or take screenshots, without OS input. Use when the person asks to screenshot, click, type into, or test the kagan window, or to QA the app. It cannot approve plugin powers.
---

Read `kg guide ui`. Use `kg ui snapshot` to find element ids, then `click`, `type`, `key`, `scroll`, and `drag` (`--hold`, then `drop` or `key escape`). Use `kg ui screenshot` for PNG files, and `kg ui design` to open the token gallery when component states or a theme need inspection. Prefer `kg ui` over OS input tools (`cliclick`, `osascript`), because `kg ui` targets the kagan window directly without taking desktop focus. Combine with other Ops (`thread`, `theme`, `diff`, …).

Drive the instance `kg status --json` confirmed; a second app is the wrong tree.

For plugin QA, run `kg plugin preview start <path>` instead of driving the person's window, and pass the `KG_DATA_DIR` and `KG_SOCKET` it prints before each `kg ui` command [decision 274].

A chat thread names its controls `chat-transcript`, `chat-prompt`, `chat-send`, `chat-cancel`, and each plugin prompt button `prompt/<plugin>/<command>`.

`kg ui` refuses person-only approvals (`person-only approvals cannot be answered with kg ui`), because only the person grants powers or answers approvals in the app. A chat plugin draws; the host types and answers.
