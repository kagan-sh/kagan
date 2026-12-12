# `kg` quick reference

Task-grouped cheat sheet for daily `kg` commands. Every command accepts `--json` and exits non-zero on failure. For the full generated flag reference, see [`kg` command](cli.md).

## Projects

```bash
kg project list
kg project add ~/code/my-app
kg project remove <project-id>
```

## Threads

```bash
kg thread run --project-id <project-id> --program claude
kg thread list
kg thread send <id> "Fix the failing test"
kg thread paste <id> --file notes.md
kg thread queue <id>
kg thread steer <id> --message <n>
kg thread stop <id>
kg thread start-again <id>
kg thread archive <id>
kg thread move <id> --project-id <project-id>
```

## Review & Preview

```bash
kg preview show <path>
kg thread details <id>
```

## Automations

```bash
kg automation open
kg automation list
kg automation add --project-id <project-id> --program claude --daily 09:00 "Daily review" "Check git status."
kg automation run <id>
kg automation pause <id>
kg automation resume <id>
```

## Usage & Environment

```bash
kg usage show
kg usage refresh
kg env list
kg env set API_KEY < secret.txt
```

## Plugins & Skills

```bash
kg plugin list
kg plugin install git:<url>@<ref> --plugin <name>
kg plugin update --all
kg skill list
kg skill new my-skill
```

## Themes, Keys & Settings

```bash
kg theme set night dark
kg preference set density compact
kg preference set usage-limits false
kg keymap check
kg diagnostics export
```

## Internal & agent commands

`kg mcp` connects an agent thread to kagan over MCP, and `kg ui` drives the window for automated tests. You rarely run either by hand.
