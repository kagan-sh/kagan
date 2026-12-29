use std::fmt::Write as _;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Instant;

use alacritty_terminal::event::{Event, EventListener};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::test::TermSize;
use alacritty_terminal::term::{Config, Term, TermMode};
use alacritty_terminal::vte::ansi::{Color, NamedColor, Processor, Rgb};

pub const MIN_COLS: u16 = 2;
pub const MAX_COLS: u16 = 1000;
pub const MIN_ROWS: u16 = 1;
pub const MAX_ROWS: u16 = 500;
/// The whole saved replay: history, the newlines that push it into scrollback, and the visible
/// redraw. History is dropped first. A visible redraw that does not fit is not stored.
pub const SNAPSHOT_MAX: usize = 4 * 1024 * 1024;
// Lines kept above the screen, per program, and the cells they may hold together: a wide
// terminal keeps fewer lines, so one thread cannot hold another's worth of memory.
const SCROLLBACK: usize = 10_000;
const SCROLLBACK_CELLS: usize = 2_000_000;

fn scrollback(cols: u16) -> usize {
    SCROLLBACK.min(SCROLLBACK_CELLS / usize::from(cols.max(1)))
}

/// `replay` is bytes `Screen::feed` already accepts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub cols: u16,
    pub rows: u16,
    pub replay: Vec<u8>,
    pub history_dropped: u32,
    pub screen_kept: bool,
}

/// How a selection starts. `Extend` moves the end of the selection that is already there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectMode {
    Simple,
    Word,
    Line,
    Block,
    Extend,
}

/// A change to the screen that waits for the reader or a settle, so a client never waits on the
/// reader's lock.
#[derive(Clone, Copy)]
pub(crate) enum Edit {
    Resize(u16, u16),
    Scroll(i32),
    Bottom,
    Select {
        mode: SelectMode,
        column: u16,
        row: u16,
        right: bool,
    },
    ClearSelection,
}

const FOREGROUND: Rgb = Rgb {
    r: 0xff,
    g: 0xff,
    b: 0xff,
};
const BACKGROUND: Rgb = Rgb {
    r: 0x0b,
    g: 0x0a,
    b: 0x09,
};

const MODES: [(TermMode, u16); 8] = [
    (TermMode::APP_CURSOR, 1),
    (TermMode::MOUSE_REPORT_CLICK, 1000),
    (TermMode::MOUSE_DRAG, 1002),
    (TermMode::MOUSE_MOTION, 1003),
    (TermMode::FOCUS_IN_OUT, 1004),
    (TermMode::UTF8_MOUSE, 1005),
    (TermMode::SGR_MOUSE, 1006),
    (TermMode::BRACKETED_PASTE, 2004),
];

const ATTRIBUTES: [(Flags, u8); 7] = [
    (Flags::BOLD, 1),
    (Flags::DIM, 2),
    (Flags::ITALIC, 3),
    (Flags::ALL_UNDERLINES, 4),
    (Flags::INVERSE, 7),
    (Flags::HIDDEN, 8),
    (Flags::STRIKEOUT, 9),
];

mod change;
mod feed;
mod kept;
mod text;
pub use kept::{Kept, KeptLine};

struct Events(Sender<Event>);

impl EventListener for Events {
    fn send_event(&self, event: Event) {
        // The listener is gone, so nobody wants the event.
        let _ = self.0.send(event);
    }
}

pub(crate) struct Screen {
    term: Term<Events>,
    processor: Processor,
    events: Receiver<Event>,
    title: Option<String>,
    change: change::Change,
}

impl Screen {
    pub(crate) fn new(cols: u16, rows: u16) -> Self {
        let (sender, events) = mpsc::channel();
        let config = Config {
            scrolling_history: scrollback(cols),
            ..Config::default()
        };
        let term = Term::new(config, &size(cols, rows), Events(sender));
        let change = change::Change::new(&term);
        Self {
            term,
            processor: Processor::new(),
            events,
            title: None,
            change,
        }
    }

    pub(crate) fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    // A program that holds the screen (`ESC[?2026h`) and never lets go must not freeze it:
    // vte leaves ending the hold to its caller. Returns what the program asked inside it.
    pub(crate) fn expire_hold(&mut self) -> Option<Vec<u8>> {
        let due = self
            .processor
            .sync_timeout()
            .sync_timeout()
            .is_some_and(|at| at <= Instant::now());
        due.then(|| {
            self.processor.stop_sync(&mut self.term);
            self.replies()
        })
    }

    // Ends a hold the program never let go of, so the text it sent is on the screen.
    pub(crate) fn end_hold(&mut self) -> Vec<u8> {
        if self.processor.sync_timeout().sync_timeout().is_some() {
            self.processor.stop_sync(&mut self.term);
        }
        self.replies()
    }

    fn replies(&mut self) -> Vec<u8> {
        let events: Vec<Event> = self.events.try_iter().collect();
        events
            .into_iter()
            .filter_map(|event| self.note(event))
            .flat_map(String::into_bytes)
            .collect()
    }

    fn note(&mut self, event: Event) -> Option<String> {
        match event {
            Event::Title(title) => {
                self.change.set_title(&mut self.title, Some(title));
                None
            }
            Event::ResetTitle => {
                self.change.set_title(&mut self.title, None);
                None
            }
            event => answer(event),
        }
    }

    pub(crate) fn apply(&mut self, edit: Edit) {
        match edit {
            Edit::Resize(cols, rows) => {
                // The budget goes in before the resize: `Term::resize` reflows the grid that
                // holds history, which is the inactive primary grid while a program holds the
                // alternate screen, and `set_options` sets the limit on exactly that grid.
                self.term.set_options(Config {
                    scrolling_history: scrollback(cols),
                    ..Config::default()
                });
                self.term.resize(size(cols, rows));
                self.change.invalidate();
            }
            Edit::Scroll(lines) => self.change.scroll(&mut self.term, Scroll::Delta(lines)),
            Edit::Bottom => self.change.scroll(&mut self.term, Scroll::Bottom),
            Edit::Select {
                mode,
                column,
                row,
                right,
            } => self.select(mode, column, row, right),
            Edit::ClearSelection => self.term.selection = None,
        }
    }

    // The view's top row is a history line while the view is scrolled back.
    fn select(&mut self, mode: SelectMode, column: u16, row: u16, right: bool) {
        let offset = i32::try_from(self.term.grid().display_offset()).unwrap_or_default();
        let last_row = self.term.screen_lines().saturating_sub(1);
        let last_column = self.term.columns().saturating_sub(1);
        let point = Point::new(
            Line(i32::try_from(usize::from(row).min(last_row)).unwrap_or_default() - offset),
            Column(usize::from(column).min(last_column)),
        );
        let side = if right { Side::Right } else { Side::Left };
        let kind = match mode {
            SelectMode::Extend => {
                if let Some(selection) = self.term.selection.as_mut() {
                    selection.update(point, side);
                }
                return;
            }
            SelectMode::Simple => SelectionType::Simple,
            SelectMode::Word => SelectionType::Semantic,
            SelectMode::Line => SelectionType::Lines,
            SelectMode::Block => SelectionType::Block,
        };
        self.term.selection = Some(Selection::new(kind, point, side));
    }

    // A line selection gets a newline after its last line from alacritty. Copying it should not
    // press Enter in a shell, so that one newline goes. Blank lines in the selection stay.
    pub(crate) fn selection_text(&self) -> Option<String> {
        let lines = self
            .term
            .selection
            .as_ref()
            .is_some_and(|selection| selection.ty == SelectionType::Lines);
        let text = self.term.selection_to_string()?;
        match text.strip_suffix('\n') {
            Some(rest) if lines => Some(rest.to_owned()),
            _ => Some(text),
        }
    }

    pub(crate) fn bracketed_paste(&self) -> bool {
        self.term.mode().contains(TermMode::BRACKETED_PASTE)
    }

    pub(crate) fn grid(&self) -> kg_domain::Grid {
        crate::grid::grid(&self.term)
    }

    pub(crate) fn draw(&self) -> String {
        let grid = self.term.grid();
        // Erase first: a client may be showing a screen of another size.
        let mut out = String::from("\x1b[?25l\x1b[0m\x1b[2J");
        for (flag, code) in MODES {
            let set = if self.term.mode().contains(flag) {
                'h'
            } else {
                'l'
            };
            // Writing to a String cannot fail.
            let _ = write!(out, "\x1b[?{code}{set}");
        }
        out.push_str(if self.term.mode().contains(TermMode::APP_KEYPAD) {
            "\x1b="
        } else {
            "\x1b>"
        });
        let mut style = (
            Color::Named(NamedColor::Foreground),
            Color::Named(NamedColor::Background),
            Flags::empty(),
        );
        write_sgr(&mut out, style);
        for (row, line) in (0..).map(Line).take(grid.screen_lines()).enumerate() {
            let _ = write!(out, "\x1b[{};1H", row + 1);
            for column in (0..grid.columns()).map(Column) {
                let cell = &grid[line][column];
                if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                    continue;
                }
                let wanted = (cell.fg, cell.bg, painted(cell.flags));
                if wanted != style {
                    style = wanted;
                    write_sgr(&mut out, style);
                }
                out.push(cell.c);
                cell.zerowidth()
                    .into_iter()
                    .flatten()
                    .for_each(|c| out.push(*c));
                // The client may count a symbol's width differently. Placing what follows keeps
                // a disagreement to that one symbol.
                if !cell.c.is_ascii() {
                    let next = column.0
                        + if cell.flags.contains(Flags::WIDE_CHAR) {
                            3
                        } else {
                            2
                        };
                    let _ = write!(out, "\x1b[{};{next}H", row + 1);
                }
            }
        }
        let cursor = grid.cursor.point;
        let _ = write!(out, "\x1b[{};{}H", cursor.line.0 + 1, cursor.column.0 + 1);
        if self.term.mode().contains(TermMode::SHOW_CURSOR) {
            out.push_str("\x1b[?25h");
        }
        out
    }
}

fn painted(flags: Flags) -> Flags {
    flags.intersection(
        Flags::BOLD
            | Flags::DIM
            | Flags::ITALIC
            | Flags::ALL_UNDERLINES
            | Flags::INVERSE
            | Flags::HIDDEN
            | Flags::STRIKEOUT,
    )
}

fn write_sgr(out: &mut impl std::fmt::Write, (fg, bg, flags): (Color, Color, Flags)) {
    let _ = out.write_str("\x1b[0");
    for (flag, code) in ATTRIBUTES {
        if flags.intersects(flag) {
            let _ = write!(out, ";{code}");
        }
    }
    let _ = out.write_char(';');
    write_color(out, fg, false);
    let _ = out.write_char(';');
    write_color(out, bg, true);
    let _ = out.write_char('m');
}

fn write_color(out: &mut impl std::fmt::Write, color: Color, background: bool) {
    let base = if background { 40 } else { 30 };
    match color {
        Color::Named(name) => match crate::grid::dim_index(name) {
            Some(index) => {
                let _ = write!(out, "{}", base + index);
            }
            None => match name as usize {
                index @ 0..8 => {
                    let _ = write!(out, "{}", base + index);
                }
                index @ 8..16 => {
                    let _ = write!(out, "{}", base + 60 + index - 8);
                }
                _ => {
                    let _ = write!(out, "{}", base + 9);
                }
            },
        },
        Color::Indexed(index) => {
            let _ = write!(out, "{};5;{index}", base + 8);
        }
        Color::Spec(Rgb { r, g, b }) => {
            let _ = write!(out, "{};2;{r};{g};{b}", base + 8);
        }
    }
}

fn size(cols: u16, rows: u16) -> TermSize {
    TermSize::new(usize::from(cols), usize::from(rows))
}

// A client never answers the program: this is the only place a query is answered.
// Nothing here knows pixels or the clipboard, so those requests get no reply.
fn answer(event: Event) -> Option<String> {
    match event {
        Event::PtyWrite(text) => Some(text),
        Event::ColorRequest(index, format) => match index {
            256 | 258 => Some(format(FOREGROUND)),
            257 => Some(format(BACKGROUND)),
            _ => None,
        },
        Event::TextAreaSizeRequest(_)
        | Event::ClipboardLoad(..)
        | Event::ClipboardStore(..)
        | Event::MouseCursorDirty
        | Event::Title(_)
        | Event::ResetTitle
        | Event::CursorBlinkingChange
        | Event::Wakeup
        | Event::Bell
        | Event::Exit
        | Event::ChildExit(_) => None,
    }
}

#[cfg(test)]
mod tests;
