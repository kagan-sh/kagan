use super::*;
use crate::screen::Screen;

fn grid(text: &str) -> Grid {
    let mut screen = Screen::new(6, 3);
    screen.feed(text.as_bytes());
    screen.grid()
}

fn first(text: &str) -> Cell {
    grid(text).lines[0][0].clone()
}

fn text(grid: &Grid, line: usize) -> String {
    grid.lines[line].iter().map(|cell| cell.c).collect()
}

#[test]
fn the_grid_has_every_line_and_column() {
    let grid = grid("one\r\ntwo");
    assert_eq!(grid.lines.len(), 3);
    assert!(grid.lines.iter().all(|line| line.len() == 6));
    assert_eq!(text(&grid, 0), "one   ");
    assert_eq!(text(&grid, 1), "two   ");
}

#[test]
fn the_cursor_shows_where_the_program_left_it() {
    let shown = grid("\x1b[2;4H").cursor.unwrap();
    assert_eq!((shown.line, shown.column), (1, 3));
    assert_eq!(grid("\x1b[?25l").cursor, None);
}

#[test]
fn default_colors_are_left_to_the_client() {
    let cell = first("x");
    assert_eq!(
        (cell.fg, cell.bg),
        (GridColor::Foreground, GridColor::Background)
    );
}

#[test]
fn numbered_colors_resolve_to_slots_or_rgb() {
    for (code, want) in [
        ("31", GridColor::Ansi(Ansi::Red)),
        ("94", GridColor::Ansi(Ansi::BrightBlue)),
        ("38;5;16", GridColor::Rgb(0, 0, 0)),
        ("38;5;67", GridColor::Rgb(95, 135, 175)),
        ("38;5;231", GridColor::Rgb(255, 255, 255)),
        ("38;5;232", GridColor::Rgb(8, 8, 8)),
        ("38;5;255", GridColor::Rgb(238, 238, 238)),
        ("38;2;1;2;3", GridColor::Rgb(1, 2, 3)),
    ] {
        assert_eq!(first(&format!("\x1b[{code}mx")).fg, want, "{code}");
    }
    assert_eq!(first("\x1b[42mx").bg, GridColor::Ansi(Ansi::Green));
}

#[test]
fn a_color_the_program_set_wins_over_the_default() {
    assert_eq!(
        first("\x1b]4;1;rgb:12/34/56\x07\x1b[31mx").fg,
        GridColor::Rgb(0x12, 0x34, 0x56)
    );
}

#[test]
fn dim_and_bright_names_resolve() {
    let colors = Colors::default();
    let named = |name| color(TermColor::Named(name), &colors);
    for (name, slot) in [
        (NamedColor::DimBlack, Ansi::Black),
        (NamedColor::DimRed, Ansi::Red),
        (NamedColor::DimGreen, Ansi::Green),
        (NamedColor::DimYellow, Ansi::Yellow),
        (NamedColor::DimBlue, Ansi::Blue),
        (NamedColor::DimMagenta, Ansi::Magenta),
        (NamedColor::DimCyan, Ansi::Cyan),
        (NamedColor::DimWhite, Ansi::White),
    ] {
        assert_eq!(named(name), GridColor::Ansi(slot), "{name:?}");
    }
    assert_eq!(named(NamedColor::BrightForeground), GridColor::Foreground);
    assert_eq!(named(NamedColor::DimForeground), GridColor::Foreground);
    assert_eq!(named(NamedColor::Cursor), GridColor::Foreground);
    assert_eq!(named(NamedColor::Background), GridColor::Background);
}

#[test]
fn inverse_swaps_the_colors() {
    let cell = first("\x1b[7;31mx");
    assert_eq!(
        (cell.fg, cell.bg),
        (GridColor::Background, GridColor::Ansi(Ansi::Red))
    );
}

#[test]
fn attributes_reach_the_cell() {
    assert_eq!(first("\x1b[1mx").weight, Weight::Bold);
    assert_eq!(first("\x1b[2mx").weight, Weight::Dim);
    assert_eq!(first("x").weight, Weight::Normal);
    assert!(first("\x1b[3mx").italic);
    assert!(first("\x1b[4:3mx").underline);
    assert!(first("\x1b[9mx").strikeout);
    let plain = first("x");
    assert!(!plain.italic && !plain.underline && !plain.strikeout);
    assert_eq!(first("\x1b[8mx").c, ' ');
}

#[test]
fn a_wide_character_leaves_a_space_after_it() {
    let grid = grid("日x");
    assert_eq!(&text(&grid, 0)[..], "日 x   ");
}

#[test]
fn combining_marks_stay_with_their_character() {
    let cell = first("e\u{301}");
    assert_eq!((cell.c, cell.zerowidth.as_slice()), ('e', &['\u{301}'][..]));
    assert!(first("e").zerowidth.is_empty());
}

#[test]
fn a_cell_stays_small_alongside_its_rare_combining_marks() {
    assert!(std::mem::size_of::<Cell>() <= 24);
}

#[test]
fn the_modes_that_change_keys_are_reported() {
    let plain = grid("");
    assert!(!plain.app_cursor && !plain.bracketed_paste);
    assert!(grid("\x1b[?1h").app_cursor);
    assert!(grid("\x1b[?2004h").bracketed_paste);
}

#[test]
fn the_screen_reports_hyperlinks_and_wrapped_rows() {
    let mut screen = Screen::new(12, 4);
    screen.feed(b"\x1b]8;;https://a.test/\x1b\\docs\x1b]8;;\x1b\\ x\r\nhttp://localhost:3000/\r\n");
    let grid = screen.grid();
    assert_eq!(grid.hyperlinks, [(0, 0..4, "https://a.test/".to_owned())]);
    assert_eq!(grid.link_at(0, 1).as_deref(), Some("https://a.test/"));
    assert_eq!(grid.wrapped[..2], [false, true]);
    assert_eq!(
        grid.link_at(2, 3).as_deref(),
        Some("http://localhost:3000/")
    );
}
