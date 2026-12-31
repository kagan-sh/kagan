---
name: audit-rules
description: Audit kagan's agent rules and skills for hygiene, duplication, stale guidance, and lessons that belong in structural checks.
disable-model-invocation: true
---

# Audit rules

Use this skill for a periodic hygiene audit of instructions and skills. Scan:

- `AGENTS.md`
- `crates/*/AGENTS.md`
- `docs/REVIEW.md`
- `.kagan/skills/*/SKILL.md`
- `crates/core/skills/*/SKILL.md`

Also read `docs/behaviour.md` when a rule makes a behaviour claim.

## Early-exit gate

Collect candidate issues first: stale claims, contradictions, duplicated guidance, missing file paths or commands, and rules that fail the hygiene test. Count only actionable items.

If there are fewer than 3 actionable items, report the count and stop immediately without editing any file.

## Rules Hygiene test

An instruction in `AGENTS.md`, a crate `AGENTS.md`, or a skill earns its place only when it is **non-obvious**, **repeated**, and **actionable**. Check every item against all three criteria. Merge duplicates, correct stale paths or commands, and remove or fold prose that fails a criterion.

## Structural Encoding Check

Mandatory before keeping or adding any prose: ask whether the lesson belongs in a structural check instead of an instruction. Check these mechanisms before editing prose:

- `scripts/check.py` for repository-wide or script invariants
- `.config/ast-grep/` for Rust syntax and lint-like bans
- `clippy.toml` for compiler-enforced lints
- a unit test for behaviour that can be proven by running code

If a lesson can be enforced structurally, encode it there and keep at most a short pointer in prose. Do not duplicate the rule in both places without a reason.

## Changes

Only after the gate passes, apply the smallest edits that resolve the findings. Keep every surviving rule non-obvious, repeated, and actionable. Do not add new gates or workflow layers. If scripts change, run `python3 -I scripts/check.py --selftest`.

## Output

Return:

1. `## Gate` — the number of actionable items and whether edits proceeded.
2. `## Findings` — a table with item, location, failed criterion, and structural encoding decision.
3. `## Changes` — what changed, or why nothing changed.
4. `## Left Alone` — candidates inspected and kept with the reason.
