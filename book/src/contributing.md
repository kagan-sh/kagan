# Contributing

Clone the repository and [build from source](start.md).

Before a pull request:

```bash
cargo fmt --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo t --workspace --locked
```

On macOS, a window change also runs `sh scripts/smoke.sh --keep --scene <the scene that shows your change>` (offscreen, no window shown). Attach the snapshot and screenshot paths.

[Design documents](https://github.com/kagan-sh/kagan/tree/main/docs) explain the code. When you change what kagan does, update `docs/behaviour.md`.

`AGENTS.md` holds this repository's rules for a person or agent. When rules and code disagree, code and tests win; fix the rule.
