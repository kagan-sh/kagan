# Critique rubric

Apply this rubric only after the Explain sections are complete. Read the relevant code where needed to confirm a finding.

Check for:

- **Correctness**: claims match the current code, tests, and documented behaviour.
- **Ownership and boundaries**: the design respects the invariants in `AGENTS.md` and the crate graph.
- **Depth and seams**: modules hide complexity behind clear entrypoints instead of leaking details.
- **Duplication and dead surface**: parallel paths, stale helpers, or public items without callers.
- **Failure handling**: typed errors, explicit state transitions, bounded inputs, and no unsafe or blocking surprises.
- **Testing**: important behaviour and regressions are covered where the existing test style places them.
- **Rules hygiene**: prose guidance is non-obvious, repeated, and actionable rather than a one-off note.

Return a `## Critique` section with one bullet per finding. Each finding must carry exactly one label:

- **Act on** — a real defect or risk with a concrete, scoped fix.
- **Consider** — a trade-off or improvement worth weighing; include the cost.
- **Noted** — a fact or limitation the person should know; no action implied.
- **Dismissed** — an apparent issue checked against the code and found not to apply; state the evidence.

Each bullet names its evidence: file path and symbol, test, or doc section. Do not edit files.
