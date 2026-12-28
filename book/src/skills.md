# Skills

A skill is a folder of instructions an agent loads for one kind of task, such as release notes or building a plugin. Its `SKILL.md`:

```markdown
---
name: release-notes
description: Write release notes from the git log.
---

Read the commits since the last tag. Group them by feature and fix.
```

Between the `---` lines are `name` (lowercase letters and hyphens, matching the folder) and `description`. The rest is instructions. The agent sees each name and description and loads instructions only when needed.

## Manage skills

```bash
kg skill list
kg skill show kg-plugin-authoring
kg skill start
kg skill new my-skill
kg skill new my-skill --project
kg skill new review-pr --template review-pr
kg skill add <path>
kg skill remove my-skill
```

- `start` opens the Skills page with the new-skill box; describe the skill and your agent writes it in a thread.
- `new` makes a folder in your skills, or in the project with `--project`. `--template` picks `blank` (default), `review-pr`, `release-notes`, or `debug-test`.
- `add` copies an existing skill folder.
- `remove` deletes one of your or a project's skills, not a built-in or plugin skill.
- Names starting with `kg-` are reserved; `new` and `add` refuse them.

## Where skills come from

Four sources; a later source wins on a duplicate name:

1. Built into `kg`.
2. Enabled plugin.
3. Your skills: `<data folder>/skills`.
4. Project: `<project>/.kagan/skills`.

A duplicate name within one source uses neither and shows an error in `kg skill list`. User and project names cannot start with `kg-`.

> [!CAUTION]
> Before starting an agent in a repository you do not trust, read `.kagan/skills`. An agent can obey instructions that damage your files.

## Built-in skills

- `kg-cli`: threads, projects, and folders.
- `kg-threads`: create and operate a thread. The note names it before a child thread; a new thread's program receives this skill.
- `kg-plugin-authoring`: make a plugin.
- `kg-prototype`: show an inline page — interactive page, chart, table, diagram, mockup, demo, report, visualization or dashboard. Inline prototypes render inert; click **Open in Preview** and **`Run scripts`** in the Preview tab to opt in to inline scripts.
- `kg-skill-creator`: write a skill.
- `kg-ui`: operate the open window from `kg`.
- `kg-plugin-commands`: `kg` commands running plugins add; only when a plugin adds one.
- `kg-customize`: change the theme, keys, preferences, agent rules, or skill folders.

### Skill discovery and loading

kagan reads only its own skill folders: built-in, plugin, `<data folder>/skills`, and `.kagan/skills`; never another app's. Each start resolves them; a change gets a new hash, so a running thread keeps its starting folder. Claude and Codex can also load them with `skill_load`; other programs do not get that tool.

### Where each program looks

- **Claude** gets the set as a plugin: `--plugin-dir` in a terminal thread, the session's plugin list in a chat.
- **Kimi** gets `--skills-dir`. That flag replaces Kimi's own discovery, so kagan also passes Kimi's usual user and project roots.
- **Pi** gets `--skill`.

A chat takes no skills-folder flags: a `claude` chat gets skills through its session, while `agy`, `codex`, `opencode`, and `kimi` chats do not receive native skill folders. `codex` and `opencode` terminal threads get no kagan skill folders either. Recognized agents without a native skills-folder integration (such as `amp`, `aider`, `goose`, `qwen`, `copilot`, `grok`, or `droid`) and unrecognized custom programs get no kagan skill folders. kagan never writes a program's global config or adds links to your repository.
