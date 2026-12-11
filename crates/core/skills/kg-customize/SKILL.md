---
name: kg-customize
description: Change how kagan looks or behaves, with its theme, keys, preferences, agent rules, or skill folders. Use when the person asks to change the theme or colors, rebind a key, turn a setting on or off, change a sidebar, or set a standing rule for agents.
---

Read `kg guide customize` for the live commands, keys, files, and limits. Change only what the person asked for:

- **Theme**: copy the active theme with `kg theme new <id>`, edit the copy (leaving built-in themes alone), and select it with `kg theme set <id> <light|dark|system>`. A theme colors the chat too.
- **Keybinding**: `kg keymap set <action> <key>` (`ToggleSidebar` or `<plugin id>:<command>`). `kg keymap get` shows saved overrides; `--reset` restores defaults.
- **Preference**: read with `kg preference get <key>`, then set with `kg preference set <key> <value>`. `density` and `font-ui` are not colors (`font-ui` names a font family).
- **Agent rules**: `kg instructions set` (or `--project <id>` for one project). See the guide for the size limit and which programs read it.
- **Skill**: create or add with `kg skill new` or `kg skill add`, then verify with `kg skill list`.
- **Slot**: `kg plugin use threads|review|chat <plugin|kagan>` (same as Settings → Installed → Replace parts).

Read the updated setting back once and tell the person what changed and where. Only the person approves plugin powers in the app; a chat plugin draws while the host handles input and approvals.
