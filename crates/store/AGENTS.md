# store: rules for changes here

Read the root `AGENTS.md` first. These rules add to it.

- Schema changes go in the `MIGRATIONS` array in `src/schema.rs`. Append a new entry and never edit an
  applied one; `user_version` is the count applied. `src/tests/schema.rs` runs the migrations, so a
  broken one fails there.
- Only `kg-core` may depend on this crate. Check: `python3 -I scripts/check.py crate-boundaries`.
- `#![forbid(unsafe_code)]` stays on `src/lib.rs`; `crate-boundaries` checks it.
- Read columns by name, not by position (`row.get(0)` is banned by the `store-positional-get` AST
  rule). Status words are typed parameters, not hand-written literals.
- Tests use an in-memory SQLite database, or a file in a `tempfile` folder when the test reopens or
  migrates it.
