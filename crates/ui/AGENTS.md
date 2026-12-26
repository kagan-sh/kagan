# ui: rules for changes here

Read the root `AGENTS.md` first. These rules add to it.

- Colors, sizes and controls come from the design layer in `docs/look.md`, never a literal or a raw kit `Button::new` in a view. Views read them through `crate::design`; `src/theme/` is the reader behind it. Check: `python3 -I scripts/check.py view-colors`, outside `src/theme/` and `src/design/`, per file and per rule against `.config/design-baseline.txt`, which may only go down.
- Views implement `Render`; stateless pieces implement `RenderOnce`. No I/O and no heavy work in `render`. Check: review.
- Shared UI state lives in GPUI entities (`Entity<T>`, `cx.notify()`, events), never `Arc<Mutex<T>>`. Check: `disallowed-types` in `crates/ui/clippy.toml`, which replaces the root `clippy.toml` for this crate, so a shared key changes in both files.
- Retained state (inputs, lists, subscriptions, tasks) is owned by an entity and kept alive by a field. Drop a `Task` or `Subscription` only to cancel it. Check: review.
- `ElementId`s stay the same across renders. Check: review.
- Every user-facing command is a GPUI action with a keybinding, and also an `Op`. Check: review.
- UI behavior is tested through GPUI's test context and the view's interface. Check: review.
- Tests wait with `wait_until`, `wait_for_screen` or `wait_for_output` in `src/tests/kagan/support.rs`; never write a second wait loop. A wait ends when its event happens, so a loaded machine runs the same test as an idle one: it moves the app on the app's own clock and spends real time only on what happens outside it (a program's output, another thread's write). Its minute is a safety net, not a speed limit. Check: review.
- Before a pull request for a UI change, run `sh scripts/smoke.sh --keep --scene <the scene that shows your change>` on macOS, add a `Screens: <the scene>` line, and embed the after screenshot in the PR body as `![what changed](https://...)` with an https:// URL; offscreen screenshots omit webview pixels, so a `Screens:` line naming `browser` or `chat` must say `(page pixels skipped)`. Check: `python3 -I scripts/check.py pr-body` with `UI_CHANGED=1`.
