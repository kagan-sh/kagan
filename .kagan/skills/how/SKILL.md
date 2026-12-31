---
name: how
description: Explain how part of the kagan codebase works, or critique it, using read-only exploration and synthesis.
disable-model-invocation: true
---

# How

Use this skill when the person asks how a module, feature, or flow works, or asks for a critique of one. This skill is read-only: never edit files, run mutating commands, or change the worktree while running it.

## Modes

- **Explain** (default): produce a grounded explanation of the requested target.
- **Critique**: run Explain first, then evaluate the explanation with [references/critique-rubric.md](references/critique-rubric.md).

## Routing

Find the target from the request and the worktree, then choose one route:

- **Simple** — one module, utility, or a single tightly scoped file: launch 1 read-only explorer, then 1 read-only explainer.
- **Complex** — multiple files, a cross-crate flow, or an unclear boundary: launch 2 to 4 parallel read-only explorers on non-overlapping slices, then 1 read-only explainer synthesizer after all explorers finish.

Assign each explorer specific files, modules, or questions. Slices must not overlap. Give every explorer [references/explorer-prompt.md](references/explorer-prompt.md) plus its slice. Give the explainer [references/explainer-prompt.md](references/explainer-prompt.md) plus the explorer reports.

## Required output

Return these sections in order:

1. `## Overview` — what the target is and why it exists, in one short paragraph.
2. `## Key Concepts` — the domain terms, types, and invariants a reader needs.
3. `## How It Works` — the live flow step by step, naming files and symbols.
4. `## Where Things Live` — a table mapping each responsibility to its file path and entrypoint.
5. `## Gotchas` — surprising behaviour, edge cases, and common misconceptions.

Ground every claim in code read during this run. Do not invent call paths; mark uncertainty explicitly.

## Critique mode

Run Explain first, then add a `## Critique` section using the rubric. Classify every finding as exactly one of:

- `Act on` — a concrete defect or risk worth fixing now.
- `Consider` — a trade-off or improvement worth weighing.
- `Noted` — context or a limitation with no action implied.
- `Dismissed` — an apparent issue that was checked and found not to apply, with evidence.

Do not edit files in Critique mode; propose changes only.

## References

- [references/explorer-prompt.md](references/explorer-prompt.md)
- [references/explainer-prompt.md](references/explainer-prompt.md)
- [references/critique-rubric.md](references/critique-rubric.md)
