# Review and delivery rules

Read root `AGENTS.md` and the touched crate's `AGENTS.md` first. This page holds the review
judgment and pull-request mechanics that are too detailed for the one-page map.

## Judgment: UX, DX, AX

Make the choice that improves the experience of the person, a developer, and an agent (UX, DX, AX)
without degrading any. Review judges the better default, not the smaller diff.

Before adding to the host or UI core, ask the **three-noes** test:

1. Does kagan itself act on it?
2. Can only the host see it?
3. Can a plugin not do it correctly?

Three noes mean it belongs in a plugin. A yes means it may belong in core, with a reason in review.

When you audit a permission or read-only classifier such as `Op::is_read_only` or `ModeRisk`, check
every enum variant exhaustively for indirect file writes, UI state mutations, and display-name risk
aliases.

## Rules hygiene

An instruction in `AGENTS.md`, a crate `AGENTS.md`, or a skill earns its place only when it is
**non-obvious**, **repeated**, and **actionable**. Do not edit those files inline during feature
work to record a lesson from the change. Propose the rule in the pull request's `## Notes` section
instead, and let a separate change add it once the case is proven.

## Surfaces to keep in step

| Surface changed | Also update |
| --- | --- |
| CLI command, flag, or help text | `book/src/cli.md` (`KG_UPDATE_CLI=1 cargo t -p kg cli_reference_matches_help`), skill command examples, `docs/behaviour.md` when behaviour changes |
| `kg-protocol` wire frames or plugin manifest schema | `crates/protocol/fixtures/v1-wire-frames.json` (`KG_UPDATE_SCHEMAS=1 cargo t -p kg-protocol`), `crates/plugins/fixtures/kagan-manifest.schema.json` (`KG_UPDATE_SCHEMAS=1 cargo t -p kg-plugins`), `docs/plugin-api.md` when the manifest changes |
| `Op`, status, or user-visible behaviour | `docs/behaviour.md`; `docs/customize.md` for preference keys |
| Skill frontmatter or lookup | `crates/core/skills/*/SKILL.md`, `docs/behaviour.md`, `docs/self-extend.md` |
| Shared Clippy settings or lints | root `clippy.toml`, `crates/ui/clippy.toml`, `crates/ui-shared/clippy.toml`, workspace `Cargo.toml`; check with `python3 -I scripts/check.py clippy-sync` |
| Pinned tool version | `scripts/<tool>-version` and the workflow that installs it; run `actionlint` on `.github/workflows/*.yml` |
| Plugin API, powers, or manifest | `docs/plugin-api.md`, `crates/plugins` typings and contract tests |
| View colours, spacing, or motion | design tokens, `docs/look.md`, `.config/design-baseline.txt` via `check.py view-colors --baseline` |

## Tests, fixes, and hand mutation

- A fix names its cause. If you cannot reproduce a bug, say so and change no code for it.
- A `fix:` commit carries a regression test that fails on the code before the fix. Reviewers verify
  this by hand: undo the fix by hand, run the test, see it fail, restore the fix.
- A test must be able to fail when its behaviour breaks; `scripts/mutants-diff.sh` finds tests that
  cannot. A test reads a `KG_*` or `KAGAN_*` variable only when it sets it itself; `test-env` is an
  AST rule over tests, `#[test]`/`#[gpui::test]`/`#[cfg(*test*)]`, and `tests/` paths.
- Tests match an error by its typed kind, never by another crate's message text. A test that starts
  a shell is `#[cfg(unix)]`; keep its shared logic in an ungated test.
- Windows: `cfg(windows)` code builds only in the `windows-clippy` and `windows-build` CI jobs, so a
  clean macOS run proves nothing about Windows. `#[cfg(...)]` covers only the item below it; when
  deleting a gated line check what the gate now covers. `python3 -I scripts/check.py wincheck` names
  the four slips a Mac build cannot see; `scripts/wincheck.py --selftest` covers `cfg(not(windows))`.
- A Windows-only failure has a cause; find it rather than changing behaviour to make the test pass.

## Pull requests

- The title is a Conventional Commit under 70 characters (`pr-title.yml`), because the squash commit
  takes it. Open the PR as a draft; the person marks it ready. Before merging an epic into main, run
  the macOS jobs by hand: `gh workflow run ci.yml --ref <branch>`.
- The body follows `.github/PULL_REQUEST_TEMPLATE.md`. A `Closes #n` line, if any, comes first.
  Never add, rename, or reorder headings (`## What`, `## Why`, `## How`, `## Notes`,
  `## Test plan`). `python3 -I scripts/check.py pr-body` checks it; CI runs it in `pr-title.yml`.
- The body reads in under a minute: about 6 sentences, 900 characters target, 1200 limit outside
  comments (`What` says what is different for the person; `Why` the problem; `How` a decision the
  diff cannot explain; `Notes` what was left alone; `Test plan` what a reviewer can repeat).
- Write as the author: first person or plain declarative, what changed and why. Never describe the
  person, the brief, an agent, or a session. Commit messages and PR bodies carry the change, not
  tooling: never add `Co-authored-by`, `Generated with`, `Assisted-by`, `Created-by`, or
  `Made-with` lines naming an AI tool, and never bypass `.githooks/commit-msg`.
- A change to `kg-core`, `kg-domain`, or `kg-store` code in any PR type needs `docs/behaviour.md` or
  a body line `Behaviour: unchanged, <at least 10 characters of real reason>`.
  `python3 -I scripts/check.py behaviour` checks it; `pr-title.yml` runs it for every PR.
- Removing a user-facing surface — an `Op` variant, a CLI command variant, a preference key, or a
  `##`/`###` heading in `docs/behaviour.md` — needs a body line
  `Removed-UX: <what was removed and its replacement or reason>` with at least 10 characters after
  the colon. `python3 -I scripts/check.py removed-ux --base origin/main` detects the removals and
  `pr-body` checks the line; `pr-title.yml` runs both.

## Screenshots and `Screens:`

- A visual or motion PR gathers visual proof before it opens or merges: render the real
  `kg --offscreen` binary with an isolated `KG_DATA_DIR`, capture the actual affected states (for
  example collapsed and expanded, dark and light, active and settled), and verify them against the
  approved mockup. Unit tests and static review alone are not visual proof.
- Before writing a UI implementation brief, trace the exact live rendering path in the real app so
  every visible element targets the real widget.
- Turn every signature visual detail of the approved mockup into an explicit item-by-item checklist
  (glyph anatomy, trough-to-peak contrast, rail nodes/connectors, live versus settled states), and
  verify each item in the captures.
- A user-facing UI change (`crates/ui` outside test-only files and Markdown docs, `vendor/kit`,
  `crates/webview`, `assets` except `assets/THIRD-PARTY-NOTICES.txt`) triggers the UI check. Changes
  under `crates/ui/src/host_client.rs` and `crates/ui/src/host_client/` are non-visual plumbing and do
  not trigger it.
- Before a PR, run `sh scripts/smoke.sh --keep --scene <the scene that shows your change>` on macOS
  and add a `Screens: <scene>` line. `pr-body` validates every scene name against
  `scripts/smoke-scenes/*.sh` (comma or space separated). Offscreen screenshots omit webview pixels:
  a `Screens:` line naming `browser` or `chat` must say `skipped` (for example
  `Screens: chat (page pixels skipped)`).
- Embed the after screenshot in the PR body as `![what changed](https://...)` or
  `<img src="https://...">`. Only GitHub attachment hosts are accepted:
  `https://github.com/user-attachments/...`, `user-images.githubusercontent.com`,
  `private-user-images.githubusercontent.com`, and `objects.githubusercontent.com`. Local paths,
  `file://`, fenced/backticked examples, and other hosts are refused.
- Keep `Screens:` lines and embedded images out of `## What`: `release-notes.py` extracts `## What`
  into GitHub releases. Put them in `## Notes` or `## Test plan`.
- `Screens: none, <reason>` needs a real reason of at least 15 characters and refuses
  missing-toolchain or local-skip excuses (`unavailable`, `metal`, `locally`, `skipped`, `no mac`,
  `cannot run`, `workaround`); a visual UI PR needs a real capture.
- Attach a fresh capture. A screenshot URL already appearing in `git log` (messages or added/removed
  file content) is refused, so a copied old screenshot cannot stand in for a new proof. The same
  normalized URL (ignoring query and fragment) may not appear twice in one PR body.
- Embedded images do not count toward the 1200-character prose limit. The check is
  `python3 -I scripts/check.py pr-body` with `UI_CHANGED=1`.

## Hooks and tools

A fresh clone enables the hooks with `git config core.hooksPath .githooks`. `.githooks/pre-commit`
runs `check.py fmt` and `check.py comments --staged` (needs the ast-grep version in
`scripts/ast-grep-version`; install with `cargo install ast-grep --version <that> --locked`).
`.githooks/pre-push` runs `python3 -I scripts/check.py all --no-jscpd --base <merge-base>` and refuses
a dirty tree or a HEAD other than the one pushed; fetch `origin/main` first. Before READY run
`python3 -I scripts/check.py all --base origin/main [body-file]`; a PR into a non-main branch passes
`--base origin/<branch>` so its Cost line matches CI. Tools are pinned in
`scripts/{typos,ast-grep,jscpd}-version`; a wrong version prints its install command. Do not bypass
hooks with `--no-verify`.
