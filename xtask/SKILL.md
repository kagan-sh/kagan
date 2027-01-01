# cargo verify

Single verification entry point for kagan (humans, agents, and CI), built on Rust 1.100.1 (`rust-toolchain.toml`) and sealed nextest (`cargo t` via `scripts/test-seal.sh`; plain `cargo test` is not the gate).

## Synopsis

```sh
cargo verify [hook|fast|review|ci] [--base <ref>] [--keep-going] [--verbose] [--measure] [--fix] [--no-slot]
cargo verify [review|ci] --check-receipt [--base <ref>]
cargo verify skill
cargo slot <cargo-args...>
```

## Modes

- `hook`: runs `python3 -I scripts/check.py all --no-jscpd --base <merge-base>` with no compiling (matches `.githooks/pre-push`).
- `fast` (default): runs `scripts/check.py all --base <merge-base>`, triggered script/hook selftests, plus `cargo clippy` (`--all-targets` and default targets, `--locked -- -D warnings`) and `cargo t` (`--locked --no-fail-fast --no-tests=pass`) on touched crates (including string path references and build-wide files).
- `review`: `fast` plus reverse-dependent clippy, optional `KAGAN_VERIFY_EXTRA` (run without a shell), and writes `verify-receipt.json` in `git rev-parse --git-dir` when the tree is clean (overwriting stale `PASSED` receipts on `FAILED` or `INCOMPLETE`).
- `ci`: runs `scripts/check.py all --base <merge-base>`, triggered script/hook selftests, plus full workspace clippy (`--all-targets` and default targets) and `cargo t --workspace --locked --no-fail-fast`, writing `verify-receipt.json` when clean (overwriting stale `PASSED` receipts on `FAILED` or `INCOMPLETE`).
- `skill`: prints this guide and exits `0`.
- `slot <cargo-args...>`: runs `cargo <cargo-args...>` under the same native cross-worktree build-slot pool as `cargo verify`.

## Build slots

`cargo verify` and `cargo slot` coordinate concurrent builds across every worktree of the repository with OS file locks under `<git-common-dir>/kagan-build-slots/`. Kernel locks release automatically on exit, panic, or a killed process.

- `heavy` (1 slot): `--workspace`, `llvm-cov`, or `test`/`nextest`/`t`/`clippy` without `-p`/`--package`.
- `light` (3 slots): `-p`/`--package` checks, clippy, tests, and other non-heavy invocations.
- `mutants` (1 slot): `mutants`.

Native slot locking is skipped when `--no-slot` is passed, `CI` is non-empty, or `KAGAN_CARGO_WRAPPER` is set.

## Flags

- `--base <ref>`: base ref for `merge-base(<ref>, HEAD)` diffing (default: `origin/main`).
- `--keep-going`: continue running remaining steps after an earlier step fails.
- `--verbose`: stream all step output live instead of quiet-on-green buffering.
- `--measure`: print a per-step status and duration table with total time.
- `--fix`: run `cargo fmt` before checks; strictly `fast`-only locally and refused in `hook`/`review`/`ci` or whenever `CI` is set.
- `--no-slot`: skip native build-slot locking for this run.
- `--check-receipt`: require a clean tree and a `PASSED` `verify-receipt.json` matching current 40-hex `HEAD`, `merge-base(<ref>, HEAD)`, and optional `review`/`ci` mode. Cannot be combined with `--keep-going`, `--verbose`, `--fix`, `--measure`, `--no-slot`, `hook`, or `fast`.
- `-h`, `--help`: print short usage help.

## Output and exit codes

- Quiet-on-green by default: passing steps buffer output and print compact `ok   <step>` lines, with explicit `passed`, `failed`, and `skipped` counts appended after nextest runs (for example `ok   cargo t (95 passed, 0 failed, 0 skipped)`). Failing steps print `FAIL <step>`, the exact command argv (`  cmd: ...`), nextest counts when present, and full captured stdout and stderr.
- Non-TTY nextest runs (pipes, CI, agent tool calls) print only the run header and final `Summary` line plus slow or failing test details, not every passing test.
- Exit `0` (`PASSED`): all executed steps passed and no uncovered non-doc files remain.
- Exit `1` (`FAILED`): a step failed, or arguments / receipt validation failed.
- Exit `3` (`INCOMPLETE`): all executed steps passed, but uncovered non-doc files remain.
- Every run prints honest `NOT RUN` lines listing skipped checks (dependents' clippy/tests, `jscpd`, dirty-tree skipped receipts, uncovered non-doc files, remaining steps after failure), `mutants (CI only)`, and other host platforms.

## Environment variables

- `CI`: non-empty skips native build-slot locking.
- `KAGAN_CARGO_WRAPPER`: optional wrapper prefixed to compiling `cargo` invocations run by `cargo verify` (supports `~/`); setting it skips native build-slot locking to avoid nested locks. NEVER wrap both outer `cargo verify` and inner `KAGAN_CARGO_WRAPPER` with a non-reentrant lock: invoke `KAGAN_CARGO_WRAPPER=<wrapper> cargo verify ...` or run the compiled `target/debug/xtask verify ...` binary directly.
- `KAGAN_VERIFY_EXTRA`: optional extra command run in `review` mode without a shell (quote-aware word splitting, `~/` program expansion, no shell expansion).
