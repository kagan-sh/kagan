---
name: kg-ui
description: Drive the kagan window with kg ui to test it, click through it, or take screenshots, without OS input. Use when the person asks to screenshot, click, type into, or test the kagan window, or to QA the app. It cannot approve plugin powers.
---

Read `kg guide ui`. Use `kg ui snapshot` to find element ids, then `click`, `type`, `key`, `scroll`, and `drag` (`--hold`, then `drop` or `key escape`). Use `kg ui screenshot` for PNG files, and `kg ui design` to open the token gallery when a component's states or a theme need a look. Do not use cliclick, osascript, or synthetic clicks. Combine with other Ops (`thread`, `theme`, `diff`, …).

Drive the instance `kg status --json` just confirmed. Snapshot that window. A second app is the wrong tree.

For plugin QA, do not drive the person's window. Run `kg plugin preview start <path>` and put the `KG_DATA_DIR` and `KG_SOCKET` it prints in front of each `kg ui` command [decision 274].

A chat thread names its controls `chat-transcript`, `chat-prompt`, `chat-send`, `chat-cancel`, and each plugin prompt button `prompt/<plugin>/<command>`; `kg ui click` that id to press it.

`kg ui` returns `person-only approvals cannot be answered with kg ui`: never answer an approval and never approve powers for them. A chat plugin draws; the host types and answers.
