# kagan: implementation map

Read `AGENTS.local.md` if present. A crate's `AGENTS.md` adds to this file.
When sources disagree: code and tests, then this file, then `docs/`. Review rules live in `docs/REVIEW.md`.

## Guiding principle
Keep one host owning SQLite truth behind one thin client seam, pack complexity into a few deep,
end-to-end-tested modules instead of dual paths, and never add a subsystem whose invariants cannot
be held on one page and debugged without an agent.

## Crates and truth
| Crate | Truth it owns | Interface |
| --- | --- | --- |
| `kg-store` | SQLite schema, migrations, typed rows, append-only event log | `Store`; only `kg-core` depends on it |
| `kg-domain` | IDs, records, statuses, `Op`/`OpResult`, grid DTOs, preferences | pure data; no GPUI, clap or `std::fs` |
| `kg-core` | One host: workspace, threads, environments, operations, event bus | `Workspace`/`WorkspaceHandle::dispatch` |
| `kg-terminal` | PTY lifecycle, VTE parser, host-owned grid and scrollback | terminal ops, `View` |
| `kg-process` | Owned process trees, timeouts, output caps, child env | process capture API |
| `kg-protocol` | Version 1 wire frames, Noise, grid DTOs | framing/Noise types |
| `kg-client` | Remote client seam over Noise IK, event replay and terminal subscriptions | `NoiseClient`, `ClientEvent` |
| `kg-plugins` | Plugin manifests, grants, host modules, sidecars, panels | `PluginHost`, host hooks |
| `kg-script` | QuickJS script host per plugin, GPUI-free | script runtime API |
| `kg-ui-shared` | Portable GPUI widgets, transcript/diff models and theme tokens | shared designs, models, tokens |
| `kg-ui` | GPUI window, views, design tokens, theme, in-process `HostClient` | `kg_ui::init`, window ops |
| `kg-webview` | macOS/Linux/Windows webview backends | webview surface |
| `kg` | CLI parser, sockets, host service commands, MCP bridge | `kg` binary |
| `kg-kit` | Vendored GPUI kit subset (`vendor/kit`) | base, components, icons |
| `kg-test-macro` | Dev-only `#[kg_test]` attribute for `kg-core` async tests | proc-macro |
| `xtask` | Single verification entry point wrapping `scripts/check.py`, scoping and receipts | `cargo verify` |

The authoritative crate graph is the diagram in `docs/architecture.md`, checked against
`scripts/check.py crate-boundaries`.

## Five hard invariants
1. **One truth.** SQLite lives only in `kg-store` and is reached only through `kg-core`. The window
   observes GPUI entities and never polls SQLite, touches the filesystem, spawns processes, or takes
   `Arc<Mutex<T>>`; clippy HIR bans enforce it. Every user-visible feature is an `Op` dispatched
   through `Workspace::dispatch`.
2. **The graph holds.** `kg-domain` and `kg-plugins` reach no GPUI through normal dependencies; `kg-domain` has no clap or filesystem access;
   `kg-core` reaches no GPUI including dev-dependencies; `kg-domain`, `kg-store`, `kg-core`,
   `kg-protocol`, `kg-client`, `kg-ui-shared` and `kg-test-macro` keep `#![forbid(unsafe_code)]`;
   `kg-ui` keeps `kg-plugins` and `kg-webview` behind its default `desktop` feature; dev-dependencies are checked.
3. **No dead surface.** Every public module/entrypoint in `kg-ui`, `kg-core`, `kg-protocol`, and
   `kg-plugins` has a non-test caller reachable from `crates/kg/src/main.rs`. Delete dead code;
   never suppress `dead_code` or `unused`.
4. **Ratchets only turn down.** Per-crate prod LOC ceilings, `impl <Type>` file scatter, comment and
   design baselines, jscpd counts, and glossary exceptions may only go down. New files start at 0;
   growth requires a `Cost:` line. New micro-files (<30 LOC) are refused outside `mod.rs`/`lib.rs`.
5. **Laconic, typed, tested.** Write the smallest code that does the ticket; states are enums matched
   exhaustively; typed errors over message matching; no doc comment on private items or narrative
   comments; names come from `docs/CONTEXT.md`. A `fix:` carries a regression test that fails without
   the fix; a behaviour change updates `docs/behaviour.md`.

## Visual UI & motion changes
- Never declare a visual or motion PR ready on unit tests and static review alone. Render the real `kg --offscreen` binary with an isolated `KG_DATA_DIR`, capture screenshots of the actual affected states (for example collapsed and expanded, dark and light, active and settled), and visually verify them against the approved mockup before opening or merging the PR.
- Before writing a UI implementation brief, trace the exact live rendering path in the real app so every visible element is targeted accurately.
- Carry every signature visual detail from an approved mockup into an explicit item-by-item checklist (glyph anatomy, trough-to-peak contrast, rail nodes/connectors, live versus settled states) so details are never dropped in translation.

## Verify
Rust 1.100.1 is pinned in `rust-toolchain.toml`. `cargo t` is pinned nextest and runs sealed through
`scripts/test-seal.sh`; plain `cargo test` is not the gate. Use `cargo verify` as the single entry
point for humans, agents, and CI:
```sh
cargo verify [hook|fast|review|ci] [--base <ref>] [--keep-going] [--verbose] [--measure] [--fix]
cargo verify [review|ci] --check-receipt [--base <ref>]
```
- `hook`: runs `python3 -I scripts/check.py all --no-jscpd --base <merge-base>` with no compiling (matches `.githooks/pre-push`).
- `fast` (default): runs `scripts/check.py all --base <merge-base>` plus clippy (`--all-targets` and default targets) and `cargo t` on touched crates (including string path references and build-wide files).
- `review`: `fast` plus reverse-dependent clippy, optional `KAGAN_VERIFY_EXTRA` (run without a shell), and writes `verify-receipt.json` in `git rev-parse --git-dir` when the tree is clean (overwriting stale `PASSED` receipts on failure/incomplete).
- `ci`: `scripts/check.py all --base <merge-base>` plus full workspace clippy and `cargo t --workspace --locked --no-fail-fast`, writing `verify-receipt.json` when clean.
- `--check-receipt` requires a clean tree and a `PASSED` receipt matching the current 40-hex `HEAD` and `merge-base(<ref>, HEAD)`.
- Output is quiet-on-green by default (compact `ok` lines; failing steps print the step name, exact command, and full captured stdout/stderr). `--verbose` streams all step output, `--measure` prints a per-step status and duration table, and `--fix` runs `cargo fmt` before checks in `fast` mode locally (refused in `review`/`ci` and whenever `CI` is set).
- Exit codes: `0` (`PASSED`), `1` (`FAILED`), `3` (`INCOMPLETE`, when executed steps passed but uncovered non-doc files remain). Honest `NOT RUN` lines list skipped checks and other platforms.
- Optional `KAGAN_CARGO_WRAPPER` prefixes compiling `cargo` invocations run by `cargo verify`. Never wrap both outer `cargo verify` and inner `KAGAN_CARGO_WRAPPER` with a non-reentrant lock: run `KAGAN_CARGO_WRAPPER=<wrapper> cargo verify ...` or invoke the compiled `xtask` binary directly.
Also run `python3 -I scripts/check.py --selftest` after changing scripts or rules. Commit messages and
pull requests never name an AI tool. Before a pull request, read `docs/REVIEW.md`.
