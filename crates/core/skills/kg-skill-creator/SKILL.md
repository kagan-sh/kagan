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
- `description` says what the skill does and when it applies, in one or two sentences. It is the only text an agent sees before loading the skill, so include the symptoms and requests that should trigger it.
- Write for goals, reasons, and completion criteria; use an ordered list only when sequence matters (such as an approval gate). Name exact `kg` commands and flags.
- Move long examples, tables, and reference material into files beside `SKILL.md` so they load only on demand.
- Use kagan's variables (`KG_THREAD_ID`, `KG_PROJECT_ID`, `KG_ENVIRONMENT_ID`, `KG_SOCKET`) and `dataDir` from `kg status --json` rather than machine-specific paths.

## Validate and test

Confirm the skill parses cleanly and resolves as intended:

```sh
kg skill list
kg skill show <name>
kg skill files <name>
```

`list` reports duplicate or reserved-name errors, `show` prints the body an agent receives, and `files` lists supporting files. Because kagan mirrors skills into each program's folder and serves them via `skill_load`, test loading in a fresh thread: verify the `description` triggers on intended requests (without firing on unrelated ones) and that the instructions complete the task cleanly. Report the skill's name, folder, and check results when done.
