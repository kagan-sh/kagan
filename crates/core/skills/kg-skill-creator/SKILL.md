---
name: kg-skill-creator
description: Create, review, or fix a kagan skill. Use when the person asks for a reusable instruction folder, a SKILL.md, a skill that triggers on a task, or a skill that should reach agents in kagan threads.
---

Read `kg guide skills` for the live contract and the order sources override.

## Where a skill goes

- User: `<dataDir>/skills`, or `kg skill new <name>`.
- Project: `<project>/.kagan/skills`, with `kg skill new <name> --project`. `--project` uses the project in `KG_PROJECT_ID`, so in a thread that names another project pass `--project --project-id <id>`, and pass `--project-id <id>` to `list`, `show` and `files` too.
- Plugin: a folder the plugin lists in `kagan.json` under `skills`.

Only user and project skills can be edited or removed. A user or project skill must not start with `kg-`; that prefix is kagan's own.

## Write the file

`SKILL.md` needs YAML frontmatter:

```yaml
---
name: release-notes
description: Write release notes from the git log. Use when the person asks for release notes, a changelog, or a summary of commits since a tag.
---
```

- `name` is lowercase, hyphenated, and matches the folder.
- `description` says what the skill does and the requests or symptoms that should trigger it, in one or two sentences. It is the only text an agent sees before it loads the skill, so it carries every word that should make the skill fire.
- Put the steps after the frontmatter. State the outcome first, then the commands in order, then the checks. Name exact `kg` commands and flags; do not invent an API.
- Move long examples, tables and reference material into files beside `SKILL.md` and point to them; the agent reads those only when it loads the skill.
- Do not write a path from one machine (`/Users/...`, `/opt/...`) unless the skill is for that machine. Use the variables kagan sets (`KG_THREAD_ID`, `KG_PROJECT_ID`, `KG_ENVIRONMENT_ID`, `KG_SOCKET`) and the data folder from `kg status --json`.

## Check it

```sh
kg skill list
kg skill show <name>
kg skill files <name>
```

`list` shows duplicate and reserved-name errors, `show` prints the body the agent gets, and `files` prints the files beside `SKILL.md`. A start mirrors the resolved skills into each program's own folder, and `skill_load` serves the same text, so a fresh thread is the real test of loading.

## Test it

Use a fresh thread for each test, so earlier context does not help the agent.

1. Ask for the task in the words that should load the skill. Check that the agent loads it, then whether it did the task right. If it did not load, fix the `description`; if it loaded but went wrong, fix the steps.
2. Ask a near miss: a request close to the topic that should not load it. If it loaded, narrow the `description`.
3. Do the same task with the skill, then without it or with the old version. Keep the version that does better and say why in one line.

Finish when the checks pass: report the skill's name, its folder, and what each check said. Stop testing when another run would teach nothing new.

Never answer an approval and never approve powers for them.
