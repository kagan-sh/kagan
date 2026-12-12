# kagan

kagan is the agentic IDE you extend by asking. It works with Claude Code, Codex, or any agent. You run an agent in a terminal or as a chat, review the files it changed, and extend the window with plugins when the built-in parts are not enough.

The window already has threads, a terminal or a chat, and the changed files. A plugin adds more of the window: a tool, a page, a command, a skill, or a theme. Your agent can write the plugin. Nothing from a plugin runs until you see what it can do and press Install.

![The kagan window: a thread list on the night sky with Archived, Automations, Skills, Plugins, Usage, and Settings in the sidebar footer, twin rounded cards for the active thread and its Changes and Details pane, and sidebar toggles at the top corners of the center header. A chat thread fixes a flaky test in its own worktree with the diff beside it. Then New plugin asks an agent for a kanban board, kagan shows what the plugin can do, and after Install the Plugins shelf lists Kanban as a page and the board opens.](window.svg)

## The window

From left to right:

- **Left sidebar.** Projects, the threads in each project, and the 2-tier sidebar footer: `+ Add project`, `Archived`, `Automations`, `Skills`, and `Plugins`, with `Usage` and `Settings` on the bottom utility rail.
- **Center.** The terminal or the chat for the thread you selected. You type to the program here.
- **Right sidebar.** Questions, changed files, details, plugin panels, the browser, and extra terminals. Drag its edge to make it wider, or give it the whole window.

[The window](window.md) describes each part. Cmd+B hides the list, and Cmd+Alt+B opens or closes the panels.

## Start here

1. [Install kagan and start a thread](start.md).
2. [Review the changes](review.md) and send comments back to the program.
3. Use the same window from a terminal with [`kg`](cli.md), when you want to.
4. [Install a plugin](plugins.md), or ask an agent to [build one](build-plugin.md), when you want the IDE to do something it does not ship with.

## What you will use

- **Threads.** One program in one folder, in a terminal or as a chat (ACP). In a git repository the thread gets its own worktree, so the project folder stays as it is. [Threads](threads.md).
- **Agents & usage.** External agent discovery (`claude`, `codex`, `agy`, `opencode`, and more), Chat vs. Terminal, and live provider usage limits. [Agents & usage](agents.md).
- **Automations.** Scheduled prompts with plain-English schedules, run history, and automatic pause on repeated failures. [Automations](automations.md).
- **Review & preview.** The diff of files the thread changed, comments pasted back to the program, and Preview with opt-in `Run scripts` for prototypes. [Review changes](review.md).
- **Plugins.** The way you extend kagan. Install one, or write a folder of JavaScript. [Plugins](plugins.md), [Build a plugin](build-plugin.md).
- **Skills.** Instructions an agent can load for one kind of task. [Skills](skills.md).
- **Themes.** `night` is the default. You can write your own, and a plugin can ship one. [Themes](themes.md).
- **Your computer.** kagan has no account and sends no telemetry. Update checks stay off until you turn them on. [Your data and privacy](data.md).

Only you can approve a plugin, or approve deleting a thread. An agent cannot do either.

## Words in this guide

- **Project.** A folder you add. A project is usually a git repository.
- **Thread.** One program in one folder of a project.
- **Program.** The command that thread runs, for example `claude`, `codex`, or a shell.
- **Plugin.** A folder of JavaScript. It can add parts of the window, commands, or tools for an agent.
- **Skill.** A folder of instructions an agent can load.
- **Personal.** The project kagan makes at the first start, for work that is not in a git repository. You cannot remove Personal.
