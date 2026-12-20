---
name: kg-customize
description: "Change kagan theme, colors, keybindings, preferences, fonts, density, agent rules, skills, or UI slots via kg instead of editing config files."
---

# Customizing kagan

You are running inside the **kagan desktop IDE**. Change kagan appearance and behavior through `kg` commands—never by editing internal database files or built-in theme files directly.

Read `kg guide customize` for the live keys, files, and size limits. Change **only** what the person asked for.

## Prefer kagan over manual file edits (DO / DON'T)

| Need | DO (use kagan) | DON'T |
| --- | --- | --- |
| Change colors or create a theme | `kg theme new <id>`, edit the copy, then `kg theme set <id> <light\|dark\|system>` | NEVER edit built-in themes or raw files in `dataDir` |
| Rebind, remove, export, import, or check keyboard shortcuts | `kg keymap set <action> <key>`, `kg keymap get`, `kg keymap check`, `kg keymap remove <action>`, `kg keymap export [path]`, `kg keymap import <path>`, `kg keymap reset [context]` | Do not edit keymap config files manually |
| Toggle a setting, sidebar, density, UI font, or safe mode | `kg preference get <key>`, then `kg preference set <key> <value>` | Do not guess keys or put `density`/`font-ui` into a theme |
| Use or leave a layout preset | `{dataDir}/layouts/<id>.json` is person-only via Settings → Appearance | Agents and plugins cannot auto-apply a layout preset; never write one to change layout |
| Set standing rules for all agents in kagan | `kg instructions set <text>` or `kg instructions set --file <path>` (add `--project <id>` for one project) | Do not run bare `kg instructions set`, and do not edit another agent's global rules file |
| Set shared environment variables or secrets | `kg env set <name> [--project]` (reads value from stdin or hidden prompt), `kg env list [--project]`, `kg env remove <name> [--project]` | Never pass secret values in CLI arguments or print them; `kg env list` shows names only |
| Create or import a skill | `kg skill new <name>` or `kg skill add <path>`, then `kg skill list` | Do not copy files into internal catalog folders |
| Replace a UI slot (`threads`, `review`, `chat`) | `kg plugin use threads\|review\|chat <plugin\|kagan>` | Do not edit plugin state files manually |
| Hide or show a plugin's rail icon | `kg plugin rail <id> hide` or `show` | Do not write `rail-hidden` by hand |

## Quick command reference

```sh
kg theme new <id>
kg theme set <id> dark
kg keymap get
kg keymap set ToggleSidebar <key>
kg keymap check
kg keymap remove <action>
kg keymap export [path]
kg keymap import <path>
kg preference get <key>
kg preference set <key> <value>
kg instructions set <text>
kg instructions set --file <path>
kg instructions get
kg env list
kg env set <name> --project
kg skill list
kg plugin use chat <plugin>
kg plugin rail <id> hide
```

- Keymap actions are built-in names (`ToggleSidebar`) or `<plugin-id>:<command>`. `kg keymap check` reports overlapping shortcuts and exits non-zero on conflicts; add `--platform windows` or `--platform linux` to check another machine.
- `density` (`compact`, `default`, or `roomy`) and `font-ui` (a font family name) are preferences, not theme colors; a theme colors chat as well.
- `chat-links-browser` (on by default) opens clicked HTTP/HTTPS links in chat inside kagan's Browser tab; disable with `kg preference set <key> <value>` using key `chat-links-browser` and value `false` to use the system browser (`terminal-links-browser` does the same for terminals).
- `plugin-safe-mode` is a boolean preference: set it with `kg preference set <key> <value>` using key `plugin-safe-mode` and value `true` to pause every plugin persistently without removing grants, settings, or data, and fill replaceable slots with built-in views (read it back with `kg preference get <key>`). For one run only, start kagan with `--safe-mode` (no preference change).
- Layout presets live in `{dataDir}/layouts/<id>.json`; only the person can choose or apply one in Settings → Appearance, never an agent or plugin. Reset to built-in is also person-only.
- Check `kg guide customize` for the `kg instructions` byte limit and which programs read it. `kg instructions set` requires `<text>` or `--file <path>` (`-` for stdin); never omit both.

## Always verify after changing

1. Read the updated setting back once (`kg theme get`, `kg keymap get`, `kg preference get <key>`, `kg instructions get`, or `kg skill list`).
2. Tell the person concisely what changed and where.
3. Only the person approves plugin powers in the app; a chat plugin draws while the host handles input and approvals.
