# kagan: rules for every change

If AGENTS.local.md exists, read it too: a maintainer's local rules.

## Build and test

- Rust 1.100.1 is pinned in `rust-toolchain.toml`. macOS links with `ld64.lld`, so run `brew install lld` first; Linux and Windows prerequisites are in `book/src/start.md`.
- `cargo t` is the alias for the pinned nextest (`cargo bin cargo-nextest run`; install `cargo-run-bin` once). Run `cargo t --workspace --locked`; one crate or test with `cargo t -p kg-core <filter>`. Plain `cargo test` is not the gate: it runs a crate's tests in one process, so a `static` set by one test leaks into the next (the `CONFIRMED` flag in `crates/ui/src/kagan/quit.rs`). A test that only fails under `cargo test` is not a bug to fix.
- Before a pull request, run: `cargo fmt --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo t --workspace --locked`.
- `too_many_lines` (over 100 lines, `clippy.toml`) fails CI: split the function. An `#[allow]` or `#[expect]` needs a `reason` and counts against `allow_expect` in the size budget.
- jscpd (copy detection) runs in CI, not in the hooks: `npx --yes jscpd@5.4.0 --config .config/jscpd.json`.

## Attribution

Commit messages and pull requests carry the change, not the tooling. Never add a `Co-authored-by`, `Generated with`, `Assisted-by`, `Created-by`, or `Made-with` line that names an AI tool, and never bypass `.githooks/commit-msg`. The hook is only a backstop.

A fresh clone turns it on with `git config core.hooksPath .githooks`.
`.githooks/pre-commit` runs only `cargo fmt --check`, so a commit takes about a second. `.githooks/pre-push-test` fails if it gains any other cargo command.
`.githooks/pre-push` runs the checks that do not compile. It refuses a dirty tree or a HEAD other than the one pushed. Fetch `origin/main` first. Install the pinned `typos` (`scripts/typos-version`).

## Pull requests

- The body follows `.github/PULL_REQUEST_TEMPLATE.md`. A `Closes #n` line, if there is one, comes first. Never add, rename or reorder a heading. Check: `scripts/pr-body-check.sh`, run by `pr-title.yml`.
- The body reads in under a minute: about 6 sentences and 900 characters across every section. `What` says what is different for the person, `Why` says the problem, `How` says a decision the diff cannot explain, `Notes` says what was left alone, `Test plan` lists checks a reviewer can repeat.
- The title is a Conventional Commit under 70 characters, because the squash commit takes it. Check: `pr-title.yml`. Open the PR as a draft; the person marks it ready.
- Write the body as its author: first person or plain declarative, what changed and why. Never describe the person, the brief, an agent or a session.
- The `Attribution` rules hold for the body too.

## Agent loop

1. Commit each working step, and push. Add commits; do not amend or force-push a pushed branch, because the merge squashes them.
2. Read the CI run: `gh run list --branch <branch>`, then `gh run view <id> --log-failed`.
3. Fix what failed, and push again.

Push with the hooks on, so `.githooks/pre-push` runs. Mutation testing (`scripts/mutants-diff.sh`) is slow: it runs only when CI is started by hand with `mutants`.
