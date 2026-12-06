---
name: kg-customize
description: Change how kagan looks or behaves, with its theme, keys, preferences, agent rules, or skill folders. Use when the person asks to change the theme or colors, rebind a key, turn a setting on or off, change a sidebar, or set a standing rule for agents.
---

Read `kg guide customize` first. It has every command, key, file, and limit.

1. Find which kind of change the person wants: a theme, a key, a preference, an agent rule, or a skill. Change only that.
2. For a theme, copy the theme in use with `kg theme new <id>`, edit the copy, then select it with `kg theme set <id> <light|dark|system>`. A theme colors the chat too. Leave the built-in themes alone.
3. For a key, run `kg keymap set <action> <key>`; the action is a name such as `ToggleSidebar`, or `<plugin id>:<command>` for a plugin command. `kg keymap get` shows the overrides already saved; `--reset` restores the default.
4. For a preference, read the current value with `kg preference get <key>`, then `kg preference set <key> <value>`. `density` and `font-ui` are not colors: `font-ui` names a font family.
5. For an agent rule, use `kg instructions set` (or `--project <id>` for one project). The guide has the size limit and which programs read it.
6. For a skill, create or add it with `kg skill new` or `kg skill add`, then check it with `kg skill list`.
7. Read the value back, and tell the person what changed and where.
8. For who draws the sidebar, the review or the chat, use `kg plugin use threads|review|chat <plugin|kagan>`; the window's Settings → Installed → Replace parts does the same.

Never answer an approval and never approve powers for them. A chat plugin draws; the host types and answers.
