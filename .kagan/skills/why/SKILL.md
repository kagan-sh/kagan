---
name: why
description: Reconstruct why a piece of kagan is designed this way from git history, commit messages, PR references, and architecture docs.
disable-model-invocation: true
---

# Why

Use this skill when the person asks why code, a module, or a behaviour is the way it is. This skill is read-only: never edit files, rewrite history, or push.

## Evidence rules

Use only these sources:

- Git history: `git log --follow -p -- <path>`, `git blame -L <start>,<end> -- <path>`, and `git show <sha>`.
- Commit messages and any PR numbers or links recorded in them: `git log --format=fuller -- <path>`.
- `docs/architecture.md` and `docs/behaviour.md`.
- PR descriptions or references only when they are available in the repository evidence the person provides.

For every factual claim, cite the commit SHA, PR reference, or doc path that supports it. If evidence is missing or you are reasoning beyond the sources, label the claim `[Inference]` and explain what would confirm it. Never present a guess as history.

## Workflow

1. Identify the file, symbol, behaviour, or decision in question.
2. Trace its history with `git log --follow` and `git blame`; read the introducing and later changing commits.
3. Read matching sections in `docs/architecture.md` and `docs/behaviour.md`.
4. Separate explicit reasons stated in evidence from explanations you infer from the code or timeline.
5. Report gaps plainly; say which commit, PR, or doc is unavailable instead of filling the gap.

## Output

Return these sections:

1. `## Question` — the exact decision or behaviour being explained.
2. `## Short Answer` — the rationale in one or two sentences.
3. `## Evidence` — a chronological list of commits, PR references, and docs with what each shows.
4. `## Trade-offs and Constraints` — alternatives that were rejected or constraints that drove the design.
5. `## Inferences and Gaps` — every `[Inference]` and every missing source, with what would resolve it.
