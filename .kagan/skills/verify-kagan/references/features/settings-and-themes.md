## Sub-features

- Settings page sections: Appearance (themes/mode/fonts), Keyboard/keymap, General, Projects, Plugins, Skills, About/Updates, Diagnostics.
- Themes: built-in (`night`, `fjord`, `ember`, `grey`), custom theme files, light/dark/system modes, live preview and persistence.
- Preferences: booleans/choices/numbers (`kg preference get/set`), device-local vs host-shared, per-window widths, `review-viewed`, density, fonts.
- Skills: bundled, user, project (`.kagan/skills`), plugin skills; list/show/open/start/new/add/update/remove.
- Keymap overrides, export/import/check, conflict messages.

## How to get to it (user POV)

- Open Settings from the footer `kagan` menu, `kg settings open`, or Cmd/Ctrl+,; choose a section in the left list.
- In Appearance pick a theme card and mode; in Keyboard edit a shortcut; in Plugins/Project sections change settings and read power/settings notes.
- Open Skills from the footer menu or `kg skill open <name>`; project skills appear from `<project>/.kagan/skills`.

## Driving it with kg ui / kg browser

- Use `kg settings open` (and `kg settings show`) then click `settings-section-...` / `settings-group-...` rows; verify with snapshots and `kg theme get`, `kg preference get <key>`, `kg keymap get`, `kg skill list`.
- For theme checks, set `kg theme set night light|dark`, capture offscreen states, and verify the sky/background pixels and that the theme persists after reopening; `scripts/smoke.sh` checks dark/light sky colors.
- For a project skill, create `<project>/.kagan/skills/<name>/SKILL.md`, call `kg skill list --project-id <id>`, and verify `kg skill show`/`skill_load` sees it; `verify-kagan` itself is such a project skill.
- Keymap checks: `kg keymap check`, `kg keymap set --replace` flows, and verify the resulting chord in the UI/shortcut sheet.

## Gotchas

- `Settings` hides the right sidebar and its drawer toggle; layout assertions must expect that.
- Device-local preferences (`<window>.*`) are not written through a remote socket; verify them on the client window.
- A custom theme file that is missing/invalid keeps the theme id but paints the default palette with a notice; a well-formed id with no file behaves differently from an invalid id.
- Changing a plugin's powers/instructions/skills asks the person's approval; synthetic input cannot approve it.
- A project skill with the reserved `kg-` prefix is refused for user/project sources; use a non-reserved name.
