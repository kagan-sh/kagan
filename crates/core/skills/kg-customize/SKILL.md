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
| Rebind or reset a keyboard shortcut | `kg keymap set <action> <key>`, `kg keymap get`, `kg keymap reset` | Do not edit keymap config files manually |
| Toggle a setting, sidebar, density, or UI font | `kg preference get <key>`, then `kg preference set <key> <value>` | Do not guess keys or put `density`/`font-ui` into a theme |
| Set standing rules for all agents in kagan | `kg instructions set` (add `--project <id>` for one project) | Do not edit `~/.claude/CLAUDE.md` when asked for kagan agent rules |
| Create or import a skill | `kg skill new <name>` or `kg skill add <path>`, then `kg skill list` | Do not copy files into internal catalog folders |
| Replace a UI slot (`threads`, `review`, `chat`) | `kg plugin use threads\|review\|chat <plugin\|kagan>` | Do not edit plugin state files manually |

## Quick command reference

```sh
kg theme new <id>
kg theme set <id> dark
kg keymap get
kg keymap set ToggleSidebar <key>
kg preference get <key>
kg preference set <key> <value>
kg instructions set
kg skill list
kg plugin use chat <plugin>
```

- Keymap actions are built-in names (`ToggleSidebar`) or `<plugin-id>:<command>`.
- `density` and `font-ui` are preferences, not theme colors (`font-ui` takes a font family name). A theme colors chat as well.
- Check `kg guide customize` for the `kg instructions` byte limit and which programs read it.

## Always verify after changing

1. Read the updated setting back once (`kg theme get`, `kg keymap get`, `kg preference get <key>`, `kg instructions get`, or `kg skill list`).
2. Tell the person concisely what changed and where.
3. Only the person approves plugin powers in the app; a chat plugin draws while the host handles input and approvals.
