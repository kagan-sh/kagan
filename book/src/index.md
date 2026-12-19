# kagan

kagan is the agentic IDE you extend by asking. It works with Claude Code, Codex, or any agent: run an agent in a terminal or chat, review what it changed, and extend the window with plugins.

A plugin adds a tool, page, command, skill, or theme. Your agent can write one. Nothing from a plugin runs until you see what it can do and press Install.

![The kagan window: a thread list on the night sky with Archived, Automations, Skills, Plugins, Usage, and Settings in the sidebar footer, twin rounded cards for the active thread and its Changes and Details pane, and sidebar toggles at the top corners of the center header. A chat thread fixes a flaky test in its own worktree with the diff beside it. Then New plugin asks an agent for a kanban board, kagan shows what the plugin can do, and after Install the Plugins shelf lists Kanban as a page and the board opens.](window.svg)

## The window

Left to right:

- **Left sidebar.** Projects, their threads, and the 2-tier footer: `+ Add project`, `Archived`, `Automations`, `Skills`, and `Plugins`, with `Usage` and `Settings` on the bottom utility rail.
- **Center.** The selected thread's terminal or chat, where you type to the program.
- **Right sidebar.** Questions, changed files, details, plugin panels, browser, and extra terminals. Drag its edge to widen it, or give it the whole window.

[The window](window.md) describes each part. Cmd+B hides the list; Cmd+Alt+B opens or closes the panels.

## Start here

1. [Install kagan and start a thread](start.md).
2. [Review the changes](review.md) and send comments back to the program.
3. Use the same window from a terminal with [`kg`](cli.md).
4. [Install a plugin](plugins.md), or ask an agent to [build one](build-plugin.md).

## What you will use

- **Threads.** One program in one folder, as a terminal or chat (ACP). In a git repository the thread gets its own worktree, so the project folder stays as it is. [Threads](threads.md).
- **Agents & usage.** External agent discovery (`claude`, `codex`, `agy`, `opencode`, and more), Chat vs. Terminal, and live provider usage limits. [Agents & usage](agents.md).
- **Automations.** Scheduled prompts with plain-English schedules, run history, and automatic pause on repeated failures. [Automations](automations.md).
- **Review & preview.** The changed files' diff, comments pasted back to the program, and Preview with opt-in `Run scripts` for prototypes. [Review changes](review.md).
- **Plugins.** Install one, or write a folder of JavaScript. [Plugins](plugins.md), [Build a plugin](build-plugin.md).
- **Skills.** Instructions an agent can load for one kind of task. [Skills](skills.md).
- **Themes.** `night` is the default; write your own, or ship one in a plugin. [Themes](themes.md).
- **Your computer.** No account and no telemetry. Update checks stay off until you enable them. [Your data and privacy](data.md).

Only you can approve a plugin or deleting a thread; an agent cannot do either.

## Words in this guide

- **Project.** A folder you add, usually a git repository.
- **Thread.** One program in one folder of a project.
- **Program.** The command a thread runs, such as `claude`, `codex`, or a shell.
- **Plugin.** A folder of JavaScript that can add parts of the window, commands, or agent tools.
- **Skill.** A folder of instructions an agent can load.
- **Personal.** The project kagan makes at first start for work outside a git repository. You cannot remove it.
