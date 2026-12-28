//! A program in a pty whose screen the host keeps in memory.

mod grid;
mod leader;
mod pty;
mod screen;
mod terminal;

pub use leader::Exit;
pub use screen::{
    Kept, KeptLine, MAX_COLS, MAX_ROWS, MIN_COLS, MIN_ROWS, SNAPSHOT_MAX, SelectMode, Snapshot,
};
pub use terminal::{Containment, ExitState, Finished, Launch, Terminal, View};
