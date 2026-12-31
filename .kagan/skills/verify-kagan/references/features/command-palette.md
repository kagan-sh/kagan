## Sub-features

- Command list opened by `OpenCommandList` (`secondary-shift-p` / Ctrl+Shift+P), search, groups, and keyboard selection.
- Built-in actions (new thread, settings, theme, review/sidebar toggles, skill, plugin commands) and disabled/unavailable rows.
- Shortcut sheet (`ShortcutSheet`) and keymap-driven conflicts.
- Saved prompts picker and its actions.
- Contextual `/` and `@` lists in chat (separate from the window palette).

## How to get to it (user POV)

- Press the command-list shortcut, or click the shortcut hint in the window; type to filter and use arrows + Enter to run a row. Escape closes.
- Open the shortcut sheet from its shortcut (or Settings → Keyboard) to see bindings and context conflicts.

## Driving it with kg ui / kg browser

- Send `kg ui key "secondary-shift-p"` (or platform equivalent), wait for the command-list elements in `kg ui snapshot --json`, then type a query and click/press Enter on the named row.
- Verify the chosen action's settled state (for example Settings opens, a plugin command runs, a theme changes) and read back state with `kg ...` getter ops.
- Use `kg keymap get`/`kg keymap check` to verify bindings and conflicts before driving the chord; `kg ui key` takes one chord or a two-key sequence in one call.

## Gotchas

- A key that only starts a longer shortcut is dropped by `kg ui key`; send the full two-key sequence in one command.
- Commands gated on a person-only approval or risky mode are refused under synthetic input; that is expected, not a palette failure.
- Row labels come from `ui_observe_as`; a built-in control that has not stated its name is not found in the snapshot.
- The palette overlays the window; closing it with Escape can also affect an underlying page only if the page handles Escape first.
- Platform chords differ (`secondary` is Cmd on macOS, Ctrl+Shift elsewhere; `primary` is Ctrl off macOS); do not hard-code macOS chords in portable checks.
