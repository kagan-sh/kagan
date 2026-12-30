---
name: verify-kagan
description: Prove a kagan change through an isolated offscreen app, real user paths, settled state, and observable snapshots.
disable-model-invocation: true
---

# Verify kagan

Use this skill when the person asks you to verify kagan end to end, before you claim a UI, CLI, plugin, or side-effect behaviour works. Proof comes from driving the isolated app through the user's path and observing the settled result, not from unit tests, a single command exit code, or a sleep.

## Doctor preflight

Run these checks first:

```sh
if [ -f .git ]; then
  echo "verify-kagan: refusing to drive the person's live socket from a linked worktree" >&2
  exit 1
fi
work=$(mktemp -d)
export KG_DATA_DIR="$work/data" KG_SOCKET="$work/kg.sock" KG_NO_START=1
unset KG_THREAD_ID KG_PROJECT_ID KG_ENVIRONMENT_ID KG_CLI
head_ts=$(git log -1 --format=%ct HEAD)
bin_ts=$(stat -f %m target/debug/kg 2>/dev/null || stat -c %Y target/debug/kg 2>/dev/null || echo 0)
[ "$bin_ts" -ge "$head_ts" ] || echo "verify-kagan: target/debug/kg is older than HEAD; rebuild before proving"
```

- Refuse in a linked worktree (`.git` is a file): the environment may still point at the person's live `KG_SOCKET`, `KG_DATA_DIR`, or thread variables. Never drive a socket you did not create.
- Enforce isolation in every verification shell: a fresh `KG_DATA_DIR`, a fresh `KG_SOCKET`, `KG_NO_START=1`, and no inherited `KG_THREAD_ID`, `KG_PROJECT_ID`, `KG_ENVIRONMENT_ID`, or `KG_CLI`.
- Start and drive only `target/debug/kg --offscreen` (or another binary with `--offscreen`); never open a visible window or capture the person's screen. Confirm `kg status --json` answers the isolated socket.
- Check build freshness against `HEAD` (and uncommitted source): a binary older than `HEAD` proves the old tree, not this change. Rebuild on a build slot before driving.

## Skeptical Proof Bar

1. **Drive the real user path.** Start where a person starts (sidebar, Settings, command palette, Browser tab, chat box, plugin panel) and act through `kg ui` / `kg browser` / `kg surface` on observed controls, not by mutating SQLite or calling an internal helper.
2. **Trigger and settle.** Show the input or action that starts the behaviour, then wait for the settled end state the person sees. Do not accept a command's `done` as the end state; wait for the final visible state (toast gone, spinner settled, card drawn, panel closed).
3. **Verify side effects.** Read back what changed through kagan's own read paths (`kg thread get`, `kg project list`, `kg plugin config get`, `kg skill list`, `kg automation list`, files on disk), and prove persistence across a fresh window or app restart when the feature claims it.
4. **Wait on observable snapshots, never sleeps.** Poll `kg ui snapshot --json`, `kg surface snapshot`, `kg browser wait`, or `scripts/smoke-scenes/common.sh` helpers (`wait_snapshot`, `wait_label`, `wait_value`) until the state appears; fail with the snapshot, console, logs, and screenshots.
5. **Capture real states.** For a visible change, render `kg --offscreen` with an isolated data dir and capture the affected states (for example closed and open, dark and light, empty and populated) before calling it proven. On failure, keep `$tmp/failure-context.md` and the captured PNGs.

## Honest manual-only boundaries

Name what offscreen synthetic driving cannot prove; never imply it did:

- **Offscreen native webview pixels where `browser` and `chat` are skipped.** Offscreen screenshots render the GPUI scene and omit native webview pixels; `scripts/smoke.sh` records these in `wait_pixels` and the skipped summary. Page pixels need `kg browser screenshot` (page engine, macOS offscreen) or a platform capture; offscreen GPUI captures never prove a webview or prototype frame's pixels.
- **OS drag/drop.** Synthetic `kg ui drag` covers internal row/panel drags only; dragging files from Finder/Explorer, or a real clipboard paste from another app, is manual. `kg ui attach` exercises the attachment path without the OS dialog.
- **Native menus.** The macOS menu bar, system context menus, file pickers, permission sheets, and tray items are outside the window event dispatch; verify their actions through the equivalent Op/keybinding where one exists and say the native surface itself was not driven.
- **Real provider auth.** ACP sign-in and OAuth flows, provider account login, WebAuthn/passkey ceremonies, and remote provider calls need the person. `scripts/acp-standin.py` proves transcript/layout behaviour only; never claim a real provider authenticated.
- **Person-only approvals.** Synthetic input refuses approvals, setup consent, question answers, and update install by design. Do not bypass that with direct SQLite writes unless the scene is explicitly testing isolated seed data; mark the approval itself unverified.

## Periodic upkeep checklist

Run this at the start and end of each verification pass:

- **clean** — the isolated app answered `window quit` and exited, no child program or HTTP server is left behind, the worktree has no stray artefacts, temp folders are known, and no test wrote into the person's data dir or socket.
- **changed** — the expected UI state changed, the expected side effect was read back, screenshots/snapshots exist for the relevant states, and `docs/behaviour.md` or tests were updated if the contract moved.
- **blocked** — the pass stopped on a named manual boundary, a missing approval, a stale binary, or a real failure. Record the step, the last snapshot, `failure-context.md`, and the temp folder path; do not report the behaviour as proven.

Feature paths and selectors live in [references/features/README.md](references/features/README.md).
