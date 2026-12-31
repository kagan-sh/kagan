## Sub-features

- ACP chat thread lifecycle: starting, active, stopping, error, start again, and stop/cancel.
- Transcript rows: user/agent messages, thoughts, tool calls, command output, diffs, plans, notices, usage, and folded work groups.
- Markdown rendering, code fences, prototype fences, and file links.
- Composer: text area, `/` command list, `@` mentions, attachments (`+`, paste, drop), send/steer/cancel, drafts per thread.
- Permission/approval cards in the composer's place; queued messages and question answers.
- Chat link routing to the Browser or Preview tab.

## How to get to it (user POV)

- Start a chat thread with `--link acp` (for UI checks, put `opencode` on PATH using `scripts/acp-standin.py`), or open an existing ACP thread row.
- The transcript is the center column; the composer sits under it with the Send button, project/branch/context row, and the `+` attach menu.
- Type a prompt and press Enter; while the agent answers, Send waits or Cmd/Ctrl+Enter steers, and the round stop button cancels the reply.
- Type `/` for agent commands or `@` for threads/projects/folders/files; click a link to open it in Browser or Preview.

## Driving it with kg ui / kg browser

- For deterministic layout/transcript checks, run the `chat` smoke scene (`scripts/smoke.sh --scene chat`) or create a chat thread with the opencode stand-in, select it, and send `fences` or `prototype`.
- Snapshot `chat-transcript` and assert code fence Copy buttons, prototype `Document` frames, and their bounds inside the transcript.
- Drive the composer with `kg ui click`/`kg ui type` and `kg ui key enter`; for attachments use `kg ui attach <path>` (refused folders and files over 35 MiB land in the box).
- Verify streaming/settled state with `wait_snapshot`/`wait_label`, not a timer; read `kg thread events <id>` to check the stored log after the UI settles.

## Gotchas

- Offscreen screenshots omit native webview pixels for prototype frames; use `wait_pixels`/report the skip, or `kg browser screenshot` for page pixels on macOS.
- The stand-in proves protocol/rendering only; never claim real provider auth, model output, or a live provider turn.
- Permission approvals and setup consent are person-only; synthetic input is refused by design. Use them as manual boundaries unless a test-only fixture is explicit.
- The chat's composer swaps for an approval card; fill/click only after the box is back.
- Prototype scripts are inert until Run scripts; clicking controls inside an inert frame proves nothing about script execution.
