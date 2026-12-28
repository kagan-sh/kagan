# core: rules for changes here

Read the root `AGENTS.md` first. These rules add to it.

- `kg-core` owns the one host workspace: SQLite through `kg-store`, the operations thread, the
  event bus, and thread lifecycle. No other crate reaches `kg-store` directly.
- No GPUI here, including dev-dependencies (temporary allowlist: `gpui-fast` until W5-A). Check:
  `python3 -I scripts/check.py crate-boundaries`.
- Background tasks, timers, SQLite work, and transports go through `Runtime`; pure file/process I/O
  runs through `Runtime::spawn_blocking`, and workspace mutations run on the operations thread.
- Public methods that exist only for tests stay behind `#[cfg(any(test, feature = "test"))]`; every
  other public entrypoint needs a non-test caller reachable from `crates/kg/src/main.rs`. Check:
  `python3 -I scripts/check.py reachability`.
- A behaviour change updates `docs/behaviour.md`; `python3 -I scripts/check.py behaviour` requires it
  or a `Behaviour: unchanged, <reason>` line.
