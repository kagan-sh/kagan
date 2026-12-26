//! A program in a pty whose screen the host keeps in memory.

mod grid;
mod leader;
mod link;
mod pty;
mod screen;
mod terminal;

pub use grid::{Ansi, Cell, Color, Cursor, Grid, Motion, Mouse, Weight, ZeroWidth};
pub use leader::Exit;
pub use link::{LinkScheme, link_scheme, links};
pub use screen::{
    Kept, KeptLine, MAX_COLS, MAX_ROWS, MIN_COLS, MIN_ROWS, SNAPSHOT_MAX, SelectMode, Snapshot,
};
pub use terminal::{Containment, ExitState, Finished, Launch, Terminal, View};
