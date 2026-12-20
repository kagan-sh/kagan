---
name: kg-skill-creator
description: "Create, review, or fix a kagan skill (SKILL.md) with kg skill commands instead of manually editing ~/.claude/skills or .agents/skills."
---

# Creating kagan Skills (`kg skill`)

You are running inside the **kagan desktop IDE**. kagan automatically mirrors skills from its own skill folders into every supported agent program and serves them through `skill_load`. A skill being loaded does not itself authorize external writes or new work—preserve the person's scope.

Read `kg guide skills` for the live contract and override order.

## Prefer kagan over manual skill directories (DO / DON'T)

| Need | DO (use kagan) | DON'T |
| --- | --- | --- |
| Create a user-wide skill | `kg skill new <name>` (writes `<dataDir>/skills/<name>/SKILL.md`) | Do not manually create files in `~/.claude/skills` or `.agents/skills` |
| Create a project-scoped skill | `kg skill new <name> --project` (writes `<project>/.kagan/skills/<name>/SKILL.md`) | Do not hardcode machine paths |
| Start from a built-in template | `kg skill new <name> --template release-notes` (`blank`, `review-pr`, `release-notes`, `debug-test`) | Do not paste a stale sample from memory |
| Import an existing skill folder | `kg skill add <path>` (add `--project` for project scope) | Do not copy into `<dataDir>/agent/catalogs/` |
| Update, remove, or open skills | `kg skill update <name> <text>`, `kg skill remove <name>`, `kg skill open`, `kg skill start` | Do not edit mirrored copies in agent folders |
| Inspect, validate, or list skills | `kg skill list`, `kg skill show <name>`, `kg skill files <name>` | Do not guess whether frontmatter parsed |
| Name a user or project skill | Lowercase hyphenated (e.g. `release-notes`) | NEVER start a user/project skill with `kg-` (reserved for kagan); skills cannot start with `kg-` |

In a thread targeting another project, pass `--project --project-id <id>` (and `--project-id <id>` to `list`, `show`, and `files`). Only user and project skills can be edited or removed. Plugin skills live in a folder listed under `skills` in `kagan.json`. `kg skill update <name> <text>` replaces the whole SKILL.md including frontmatter; `kg skill remove <name>` deletes a user or project skill; `kg skill open` and `kg skill start` open the Skills page (start opens the New skill box).

## Write `SKILL.md` for reliable triggering (including small models)

```yaml
---
name: release-notes
description: Write release notes from the git log. Use when the person asks for release notes, a changelog, or a summary of commits since a tag.
---
```

- `name`: lowercase, hyphenated, exact match to the folder name.
- `description`: one nonempty line—this is the **only** text an agent sees before loading the skill. State what it does, concrete trigger phrases/symptoms, and what built-in habit it replaces (if any).
- Body: lead with a 1-line context statement and a short DO / DON'T table with exact 1-line commands. Use an ordered list only when sequence matters (such as an approval gate).
- Move substantial mode-specific procedures or long reference tables into a `references` subfolder beside `SKILL.md`. State in `SKILL.md` **when** to read each reference file so agents load only relevant files on demand rather than reading all references unconditionally.
- Edit built-in and plugin skills at their source, never in mirrored runtime copies. Use kagan env vars (`KG_THREAD_ID`, `KG_PROJECT_ID`, `KG_ENVIRONMENT_ID`, `KG_SOCKET`) and `dataDir` from `kg status --json` rather than hardcoded paths.

## Validate and test

```sh
kg skill list
kg skill show <name>
kg skill files <name>
```

1. Confirm `kg skill list` reports zero duplicate or reserved-name errors.
2. Confirm `kg skill show <name>` prints the exact body an agent will receive, and `kg skill files <name>` lists all supporting files.
3. Test in a fresh thread: check both **should-trigger** prompts and **should-not-trigger** near-misses. Run a fresh-thread eval and read the result:

```sh
kg thread run --link acp --project-id $KG_PROJECT_ID --program claude --title skill-eval --prompt '<prompt>'
kg thread events <id> --kind message --limit 20 --order desc
```

4. Compare the reply with the expected skill load: a near-miss must not trigger the skill. Report the skill name, folder path, and check results.
