# kagan: rules for every change

If AGENTS.local.md exists, read it too: a maintainer's local rules.

When sources disagree, the code and its tests win, then this file, then `docs/`. Read a crate's own `AGENTS.md` before you change it; it adds to these rules.

Make the choice that improves the experience of the person, a developer and an agent (UX, DX, AX) without degrading any; review judges it. The diagram in `docs/architecture.md` draws the `EXPECTED` table in `scripts/check.py` (`crate-boundaries`): the script checks the graph, and review keeps the diagram in step.

## Build and test

- Rust 1.100.1 is pinned in `rust-toolchain.toml`. macOS links with Apple's `ld` from the Xcode command line tools (Xcode 15 or later); Linux and Windows prerequisites are in `book/src/start.md`.
- `cargo t` is the alias for the pinned nextest (`cargo bin cargo-nextest run`; install `cargo-run-bin` once). Run `cargo t --workspace --locked`; one crate or test with `cargo t -p kg-core <filter>`. Plain `cargo test` is not the gate: it runs a crate's tests in one process, so a `static` set by one test leaks into the next (the `CONFIRMED` flag in `crates/ui/src/kagan/quit.rs`). A test that only fails under `cargo test` is not a bug to fix.
- On macOS and Linux, `cargo t` runs every test through `scripts/test-seal.sh` (`.config/nextest.toml`), here and in CI: no git config, no installed agent, no login PATH, no kagan thread's `KG_*`, `TMPDIR=/tmp`, UTC. A test that passes on a Mac and fails on a runner is then not about the machine. A test that needs a program, a branch name or a path makes its own.
- Before a pull request, run: `cargo fmt --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo t --workspace --locked`.
- `too_many_lines` (over 100 lines, `clippy.toml`) fails CI. A line count is an alarm, not a goal: split only along a real seam a reader would look for; never extract a helper just to get under the count, and never add a bool or kind-flag parameter to merge things that differ. When the function is one coherent unit, keep it whole with `#[expect(clippy::too_many_lines, reason = "...")]`; the marker counts against `allow_expect` in the size budget.
- jscpd (copy detection, tests included) runs in CI, not in the hooks via `python3 -I scripts/check.py jscpd`: it fails when clones or duplicated lines exceed `.config/jscpd-baseline.txt`, which may only go down (raise it in the same PR for a deliberate kept copy with a `Cost:` line); `python3 -I scripts/check.py all` runs it, and pre-push passes `--no-jscpd`.

## Windows

- `cfg(windows)` code builds only in the `windows-clippy` and `windows-build` CI jobs; a clean macOS run proves nothing about it.
- `#[cfg(...)]` covers the one item below it. When you delete a gated line, check what the gate now covers: a leftover gate on a `use` fails only on Windows.
- A test that starts a shell is `#[cfg(unix)]`; keep the rest of its logic in an ungated test.
- A Windows-only failure has a cause. Find it; do not change behaviour to make the test pass.
- Pre-push runs `python3 -I scripts/check.py wincheck` (`scripts/wincheck.py`) on `origin/main...HEAD` and names four shapes a Mac build cannot see: ungated code using a `cfg(unix)` fn or import, an ungated import whose only users are gated, and a private or crate-visible helper whose every caller is gated. It reads attributes, braces and names, not types, so a Windows-only clippy lint (clippy's `borrow_as_ptr`: `&mut free` where `&raw mut free` is meant) and anything only a real Windows build reaches stay in the CI jobs. Its cases: `python3 -I scripts/wincheck.py --selftest`.

## Laconic

- Write the smallest code that does the ticket: no speculative options, no trait with one implementor, no wrapper that only forwards.
- Before you write a helper, a check, or a start path, search for the one that exists and call it.
- Delete what you replace: no shims, no dead code. `python3 -I scripts/check.py size-budget` fails a `dead_code` allow.
- No comments except where the code would surprise a reader. No doc comments on private items. `python3 -I scripts/check.py comments` (ast-grep rules in `.config/ast-grep/`) refuses a doc comment on a private item and the narrative phrases, and the per-file count in `.config/comment-baseline.txt` only goes down (`--base <ref>` refuses a rise over the base).
- Names come from `docs/CONTEXT.md`, one word per concept; `python3 -I scripts/check.py glossary` fails a banned synonym.
- Before adding to the host or UI core, ask: does kagan itself act on it, can only the host see it, can a plugin not do it correctly? Three noes mean it belongs in a plugin.

## Idiomatic Rust

- Errors: `Result` and `?`; `thiserror` in library crates. `python3 -I scripts/check.py crate-boundaries` keeps `anyhow` in `kg`, and clippy denies `unwrap`/`expect` outside tests.
- States are enums, matched exhaustively. Parse at the boundary, pass typed values inside.
- Borrow before you clone; iterators before index loops; `impl Trait` in argument position for single-use generics.
- Visibility is the smallest that compiles; the `unreachable_pub` lint flags the rest.

## Fixes and tests

- A fix names its cause. If you cannot reproduce a bug, say so and change no code for it.
- A `fix:` commit carries a regression test that fails on the code before the fix: undo the fix by hand, see it fail, restore.
- A test must be able to fail when its behaviour breaks; `scripts/mutants-diff.sh` shows the ones that cannot.
- A test reads a `KG_*` or `KAGAN_*` variable only when it sets it itself; `python3 -I scripts/check.py test-env` fails a direct read.
- A test matches an error by its typed kind, never by another crate's message text.

## Docs and the size budget

- A `feat` or `fix` that changes kg-core or kg-domain code says the new behaviour in `docs/behaviour.md`; `python3 -I scripts/check.py behaviour` fails it otherwise, unless the body says `Behaviour: unchanged, <why>`. Other PR types are review.
- A non-obvious architectural invariant belongs in `docs/architecture.md` under `## Design invariants`, grouped by area.
- `python3 -I scripts/check.py size-budget` compares product Rust with the PR's base. When it grows, paste the `Cost:` line the script prints into the PR body; `python3 -I scripts/check.py pr-body` checks it.

## Attribution

Commit messages and pull requests carry the change, not the tooling. Never add a `Co-authored-by`, `Generated with`, `Assisted-by`, `Created-by`, or `Made-with` line that names an AI tool, and never bypass `.githooks/commit-msg`. The hook is only a backstop.

A fresh clone turns it on with `git config core.hooksPath .githooks`.
`.githooks/pre-commit` runs `python3 -I scripts/check.py fmt` and the comment check (`python3 -I scripts/check.py comments --staged`, which needs the ast-grep version in `scripts/ast-grep-version`; install it with `cargo install ast-grep --version <that version> --locked`), so a commit takes about a second. `.githooks/pre-push-test` fails if it gains any other cargo command.
`.githooks/pre-push` runs the checks that do not compile through `python3 -I scripts/check.py all --no-jscpd` with the base size-budget and comment-baseline ratchets, among them that `assets/THIRD-PARTY-NOTICES.txt` was made from this `Cargo.lock` (`python3 -I scripts/check.py notices`), and refuses a dirty tree or a HEAD other than the one pushed; fetch `origin/main` first. Before READY run `python3 -I scripts/check.py all [body-file]`: plain adds jscpd, and `python3 -I scripts/check.py pr-body` when given a body file; a PR into a branch other than main passes `--base origin/<that branch>` so its Cost line matches CI. The tools are pinned in `scripts/{typos,ast-grep,jscpd}-version`; a wrong version prints its install command.

## Pull requests

- The body follows `.github/PULL_REQUEST_TEMPLATE.md`. A `Closes #n` line, if there is one, comes first. Never add, rename or reorder a heading. Check: `python3 -I scripts/check.py pr-body`, run by `pr-title.yml`.
- The body reads in under a minute: about 6 sentences, 900 characters as the target and 1200 as the limit the check enforces. `What` says what is different for the person, `Why` says the problem, `How` says a decision the diff cannot explain, `Notes` says what was left alone, `Test plan` lists checks a reviewer can repeat.
- A user-facing UI change (`crates/ui` outside test-only files and Markdown docs, `vendor/kit`, `crates/webview`, `assets` except `assets/THIRD-PARTY-NOTICES.txt`) needs a `Screens: <scene>` line and an embedded screenshot with an `https://` URL in the PR body (`![what changed](https://...)` or `<img src="https://...">`); local image paths and `file://` URLs do not render on GitHub. Embedded images do not count toward the 1200-character limit. Check: `python3 -I scripts/check.py pr-body` with `UI_CHANGED=1`.
- The title is a Conventional Commit under 70 characters, because the squash commit takes it. Check: `pr-title.yml`. Open the PR as a draft; the person marks it ready.
- Before merging an epic into main, run the macOS jobs by hand on the epic branch: `gh workflow run ci.yml --ref <branch>`.
- Write the body as its author: first person or plain declarative, what changed and why. Never describe the person, the brief, an agent or a session.
- The `Attribution` rules hold for the body too.

## Agent loop

1. Commit each working step, and push. Add commits; do not amend or force-push a pushed branch, because the merge squashes them.
2. Read the CI run: `gh run list --branch <branch>`, then `gh run view <id> --log-failed`.
3. Fix what failed, and push again.

Push with the hooks on, so `.githooks/pre-push` runs. Mutation testing (`scripts/mutants-diff.sh`) is slow: it runs only when CI is started by hand with `mutants`.
