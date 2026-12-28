//! SQLite: migrations, typed reads and writes, and the append-only event log.

#![forbid(unsafe_code)]
// Every fallible call returns `Error`: a SQLite failure, or `NotFound` from a write that names a missing row.
#![expect(
    clippy::missing_errors_doc,
    reason = "the store documents its error contract at the module level"
)]

mod column;
mod error;
mod schema;
mod store;
#[cfg(any(test, feature = "test"))]
#[path = "tests/support.rs"]
mod support;
#[cfg(test)]
mod tests;

pub use error::{Error, Result};
pub use store::{OpenTurn, ScreenRow, Seed, SeqRange, Store};
