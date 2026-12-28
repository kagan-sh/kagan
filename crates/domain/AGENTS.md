# domain: rules for changes here

Read the root `AGENTS.md` first. These rules add to it.

- No GPUI here, not even through a dependency. Check: `python3 -I scripts/check.py crate-boundaries` fails when a GPUI crate is reachable from `kg-domain`.
- No `clap` and no `std::fs` here. The CLI AST and its help text live in `crates/kg/src/cli/op`, and host-only parsers live in `kg-core` and `kg-ui`. Check: `crate-boundaries` bans both.
- The types other crates share are defined here once. Other crates import them and never define a second copy. Check: review.
- Input checks for an `Op` live in `crates/core/src/check.rs`. Check: review.
- The CLI derives from the AST in `crates/kg/src/cli/op`. A changed doc comment or field there means `book/src/cli.md` needs regenerating (see `crates/kg/AGENTS.md`). Check: `cli_reference_matches_help`.
