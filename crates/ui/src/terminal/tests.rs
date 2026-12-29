use std::sync::Arc;

use gpui::{FontStyle, FontWeight, ShapedLine, SharedString, TestAppContext, font, px, size};
use kg_domain::{Cell, Grid, GridColor, Weight, ZeroWidth};

use super::pointer::{
    cell_at, copy_on_select_enabled, finishes_selection, hovered_link, wheel_bytes,
};
use super::{cell_size_from, dimensions, fits_program, is_new_fit, scoped_id};
use kg_ui_shared::terminal::glyphs::{Glyphs, Style, background_spans, runs, text_run};
use kg_ui_shared::terminal::{draws_cursor, steps};

#[test]
fn an_ended_terminal_keeps_its_cursor_out_of_the_paint() {
    assert!(!draws_cursor(false, true));
    assert!(draws_cursor(true, true));
    assert!(!draws_cursor(true, false));
}

#[test]
fn a_fit_is_sent_only_when_the_window_fits_and_the_size_changes() {
    assert!(is_new_fit(None, 80, 24));
    assert!(is_new_fit(Some((80, 24)), 81, 24));
    assert!(!is_new_fit(Some((80, 24)), 80, 24));
    assert!(!is_new_fit(None, 19, 24));
    assert!(!is_new_fit(None, 80, 4));
}

fn cell(c: char) -> Cell {
    Cell {
        c,
        zerowidth: ZeroWidth::default(),
        fg: GridColor::Foreground,
        bg: GridColor::Background,
        weight: Weight::Normal,
        italic: false,
        underline: false,
        strikeout: false,
    }
}

#[test]
fn the_area_holds_whole_cells_within_the_host_limits() {
    let cell = size(px(10.), px(20.));
    assert_eq!(dimensions(size(px(805.), px(479.)), cell), (80, 23));
    assert_eq!(dimensions(size(px(800.), px(480.)), cell), (80, 24));
    assert_eq!(dimensions(size(px(0.), px(0.)), cell), (2, 1));
    assert_eq!(dimensions(size(px(1e6), px(1e6)), cell), (1000, 500));
}

#[test]
fn steps_count_columns() {
    assert!((steps(3) - 3.).abs() < f32::EPSILON);
    assert!((steps(usize::MAX) - f32::from(u16::MAX)).abs() < f32::EPSILON);
}

#[test]
fn cells_of_one_style_are_one_run() {
    let mut bold = cell('b');
    bold.weight = Weight::Bold;
    let mut accent = cell('e');
    accent.zerowidth = vec!['\u{301}'].into();
    let line = [cell('a'), cell('a'), bold, accent];
    let (text, styles) = runs(&line);
    assert_eq!(text, "aabe\u{301}");
    let lengths: Vec<usize> = styles.iter().map(|(len, _)| *len).collect();
    assert_eq!(lengths, [2, 1, 3]);
    assert_eq!(styles[1].1.weight, Weight::Bold);
    assert_eq!(styles[2].1, Style::of(&cell('x')));
}

#[test]
fn every_style_field_splits_a_run() {
    let mut italic = cell('i');
    italic.italic = true;
    let mut underline = cell('u');
    underline.underline = true;
    let mut strikeout = cell('s');
    strikeout.strikeout = true;
    let mut red = cell('r');
    red.fg = GridColor::Rgb(1, 0, 0);
    let line = [cell('a'), italic, underline, strikeout, red, cell('b')];
    assert_eq!(runs(&line).1.len(), 6);
}

#[test]
fn only_colored_backgrounds_are_painted() {
    let tinted = |c| {
        let mut cell = cell(c);
        cell.bg = GridColor::Rgb(9, 9, 9);
        cell
    };
    let mut other = cell('o');
    other.bg = GridColor::Rgb(1, 1, 1);
    let line = [
        cell('a'),
        tinted('b'),
        tinted('c'),
        other,
        cell('d'),
        tinted('e'),
    ];
    let mut spans = Vec::new();
    background_spans(&line, |column, columns, color| {
        spans.push((column, columns, color));
    });
    assert_eq!(
        spans,
        [
            (1, 2, GridColor::Rgb(9, 9, 9)),
            (3, 1, GridColor::Rgb(1, 1, 1)),
            (5, 1, GridColor::Rgb(9, 9, 9)),
        ]
    );
}

fn near(length: gpui::Pixels, want: f32) -> bool {
    (length.as_f32() - want).abs() < 0.001
}

#[test]
fn a_measured_advance_is_the_cell_width() {
    let cell = cell_size_from(Some(px(8.)), px(10.));
    assert!(near(cell.width, 8.));
    assert!(near(cell.height, 13.));
}

#[test]
fn a_font_that_measures_nothing_gets_six_tenths_of_its_size() {
    for advance in [None, Some(px(0.)), Some(px(-3.))] {
        let cell = cell_size_from(advance, px(10.));
        assert!(near(cell.width, 6.), "{advance:?}");
    }
}

fn style(weight: Weight, italic: bool, decorated: bool) -> Style {
    Style {
        fg: GridColor::Rgb(255, 0, 0),
        weight,
        italic,
        underline: decorated,
        strikeout: decorated,
    }
}

fn init_theme(cx: &mut TestAppContext) -> tempfile::TempDir {
    crate::tests::kagan::theme_only(cx)
}

#[gpui::test]
fn a_bold_italic_run_is_drawn_so(cx: &mut TestAppContext) {
    let _data = init_theme(cx);
    let family = font("Inter");
    let run = cx.update(|cx| text_run(3, style(Weight::Bold, true, true), &family, cx));
    assert_eq!(run.len, 3);
    assert_eq!(run.font.weight, FontWeight::BOLD);
    assert_eq!(run.font.style, FontStyle::Italic);
    assert!(run.underline.is_some());
    assert!(run.strikethrough.is_some());
}

#[gpui::test]
fn a_plain_run_is_regular_and_undecorated(cx: &mut TestAppContext) {
    let _data = init_theme(cx);
    let family = font("Inter");
    let run = cx.update(|cx| text_run(1, style(Weight::Normal, false, false), &family, cx));
    assert_eq!(run.font.weight, FontWeight::NORMAL);
    assert_eq!(run.font.style, FontStyle::Normal);
    assert!(run.underline.is_none());
    assert!(run.strikethrough.is_none());
    assert!((run.color.a - 1.).abs() < 0.001);
}

#[gpui::test]
fn a_dim_run_is_faded(cx: &mut TestAppContext) {
    let _data = init_theme(cx);
    let family = font("Inter");
    let run = cx.update(|cx| text_run(1, style(Weight::Dim, false, false), &family, cx));
    assert_eq!(run.font.weight, FontWeight::NORMAL);
    assert!((run.color.a - 0.6).abs() < 0.001, "{}", run.color.a);
}

#[gpui::test]
fn glyphs_reuse_cached_lines_until_a_key_changes(cx: &mut TestAppContext) {
    let _data = init_theme(cx);
    let grid = Arc::new(Grid {
        lines: vec![vec![cell('a')]],
        ..Grid::default()
    });
    let family = font("Inter");
    let terminal = cx.update(|cx| {
        crate::theme::ThemeState::global(cx)
            .read(cx)
            .palette
            .terminal()
    });
    let mut changed_terminal = terminal;
    changed_terminal.fg = kg_core::Color::new(0x12_3456);
    let font_size = px(12.);
    let cell_width = px(8.);
    let mut glyphs = Glyphs::new(&grid, &family, font_size, terminal, cell_width);
    let keep = |glyphs: &mut Glyphs| {
        let mut line = ShapedLine::default();
        line.text = SharedString::from("cached");
        glyphs.lines[0] = Some(line);
    };
    let cached = |glyphs: &Glyphs| {
        glyphs.lines[0]
            .as_ref()
            .is_some_and(|line| line.text.as_ref() == "cached")
    };
    keep(&mut glyphs);
    glyphs.reuse(&grid, &family, font_size, &terminal, cell_width);
    assert!(cached(&glyphs), "an unchanged key rebuilt the lines");

    let other_grid = Arc::new((*grid).clone());
    glyphs.reuse(&other_grid, &family, font_size, &terminal, cell_width);
    assert!(cached(&glyphs), "a same-text grid rebuilt the lines");
    keep(&mut glyphs);

    let mut changed = Grid {
        lines: vec![vec![cell('a')], vec![cell('b')]],
        ..Grid::default()
    };
    let changed_grid = Arc::new(changed.clone());
    glyphs.reuse(&changed_grid, &family, font_size, &terminal, cell_width);
    assert!(cached(&glyphs), "an unchanged first line was rebuilt");
    assert_eq!(glyphs.lines.len(), 2);
    changed.lines[1][0].c = 'c';
    let changed_grid = Arc::new(changed);
    glyphs.reuse(&changed_grid, &family, font_size, &terminal, cell_width);
    assert!(cached(&glyphs), "the unchanged first line was rebuilt");
    assert!(
        glyphs.lines[1].is_none(),
        "the changed line was not rebuilt"
    );

    glyphs.reuse(&changed_grid, &family, px(14.), &terminal, cell_width);
    assert!(!cached(&glyphs), "a new font size kept the old lines");
    keep(&mut glyphs);

    let other_font = font("Mono");
    glyphs.reuse(&changed_grid, &other_font, px(14.), &terminal, cell_width);
    assert!(!cached(&glyphs), "a new font kept the old lines");
    keep(&mut glyphs);

    glyphs.reuse(
        &changed_grid,
        &other_font,
        px(14.),
        &changed_terminal,
        cell_width,
    );
    assert!(!cached(&glyphs), "a new palette kept the old lines");
    keep(&mut glyphs);

    glyphs.reuse(
        &changed_grid,
        &other_font,
        px(14.),
        &changed_terminal,
        px(9.),
    );
    assert!(!cached(&glyphs), "a new cell width kept the old lines");
    keep(&mut glyphs);

    glyphs.reuse(
        &changed_grid,
        &other_font,
        px(14.),
        &changed_terminal,
        px(9.),
    );
    assert!(cached(&glyphs), "an unchanged key rebuilt the lines");
}

#[test]
fn scoped_element_ids_separate_main_and_extra_terminals() {
    assert_eq!(
        scoped_id(None, "terminal"),
        gpui::ElementId::Name("terminal".into())
    );
    let extra = scoped_id(Some(1), "terminal");
    assert_ne!(extra, scoped_id(None, "terminal"));
    assert_ne!(extra, scoped_id(Some(2), "terminal"));
    assert_ne!(extra, scoped_id(Some(1), "terminal-grid"));
}

#[test]
fn wheel_scrolls_are_buffered_into_one_report() {
    let mouse = kg_domain::Mouse {
        motion: kg_domain::Motion::Click,
        sgr: true,
    };
    let spot = super::mouse::Spot { column: 2, row: 3 };
    let mods = gpui::Modifiers::default();
    let one = super::mouse::report(
        Some(super::mouse::Button::WheelUp),
        super::mouse::Phase::Press,
        spot,
        mods,
        mouse,
    )
    .expect("a report");
    let bytes = wheel_bytes(mouse, super::mouse::Button::WheelUp, spot, mods, 3);
    assert_eq!(bytes, one.repeat(3));
}

#[cfg(target_os = "macos")]
#[gpui::test]
fn a_nerd_font_icon_draws_from_the_installed_nerd_font(cx: &mut TestAppContext) {
    use gpui::PlatformTextSystem as _;

    // A file icon, which eza prints in front of `README.md` and `AGENTS.md`.
    const ICON: char = '\u{f48a}';
    let _data = init_theme(cx);
    let text = gpui_apple::AppleTextSystem::new();
    let installed = text.all_font_names();
    if !installed.iter().any(|name| name.contains("Nerd Font")) {
        return; // no Nerd Font on this machine, so there is nothing to draw the icon with
    }
    let primary = text
        .font_id(&font("JetBrains Mono"))
        .expect("the mono face resolves");
    if text.glyph_for_char(primary, ICON).is_some() {
        return; // this machine's mono face already draws the icon
    }
    cx.update(|cx| {
        crate::theme::ThemeState::global(cx).update(cx, |state, _| {
            state.set_installed_fonts_for_test(installed);
        });
    });
    let mono = cx.update(|cx| crate::theme::mono_font(cx));
    let icons = cx
        .update(|cx| {
            crate::theme::ThemeState::global(cx)
                .read(cx)
                .icon_fonts()
                .cloned()
        })
        .expect("a Nerd Font is named");
    let fallbacks = mono
        .fallbacks
        .as_ref()
        .expect("the mono face names the Nerd Fonts")
        .fallback_list();
    assert_eq!(
        fallbacks,
        icons.fallback_list(),
        "the terminal asks for every installed Nerd Font"
    );
    let first = icons
        .fallback_list()
        .first()
        .expect("a Nerd Font is named")
        .clone();
    let drawn = text
        .font_id(&mono)
        .expect("the mono face with fallbacks resolves");
    let nerd = text
        .font_id(&font(first.clone()))
        .expect("the Nerd Font resolves");
    let runs = [gpui::FontRun {
        len: ICON.len_utf8(),
        font_id: drawn,
    }];
    let layout = text.layout_line(&ICON.to_string(), px(12.), &runs);
    assert_eq!(
        layout.runs.first().map(|run| run.font_id),
        Some(nerd),
        "{first} draws the icon, not the missing-glyph box"
    );
    let icon = text
        .glyph_for_char(nerd, ICON)
        .expect("the Nerd Font has the icon");
    let letter = text
        .glyph_for_char(nerd, 'm')
        .expect("the Nerd Font has letters");
    assert_eq!(
        text.advance(nerd, icon)
            .expect("the icon has a width")
            .width,
        text.advance(nerd, letter)
            .expect("a letter has a width")
            .width,
        "the icon takes one cell, so the columns after it keep their place"
    );
    assert_eq!(
        text.glyph_for_char(drawn, 'm'),
        text.glyph_for_char(primary, 'm'),
        "letters still draw from the mono face"
    );
}

#[gpui::test]
fn the_terminal_font_falls_back_to_the_installed_nerd_fonts(cx: &mut TestAppContext) {
    let _data = init_theme(cx);
    let installed = [
        "Inter",
        "FiraCode Nerd Font",
        "JetBrains Mono",
        "JetBrainsMono Nerd Font",
        "JetBrainsMono Nerd Font Mono",
        "Symbols Nerd Font Mono",
    ]
    .map(String::from);
    cx.update(|cx| {
        crate::theme::ThemeState::global(cx).update(cx, |state, _| {
            state.set_installed_fonts_for_test(installed.to_vec());
        });
    });
    let mono = cx.update(|cx| crate::theme::mono_font(cx));
    let expected = [
        "JetBrainsMono Nerd Font Mono",
        "JetBrainsMono Nerd Font",
        "Symbols Nerd Font Mono",
        "FiraCode Nerd Font",
    ]
    .map(String::from);
    assert_eq!(
        mono.fallbacks
            .expect("the mono face names the Nerd Fonts")
            .fallback_list(),
        expected.as_slice(),
        "the patch of the mono face comes first, its Mono variant before the proportional one"
    );
    cx.update(|cx| {
        crate::theme::ThemeState::global(cx).update(cx, |state, _| {
            state.set_installed_fonts_for_test(vec!["Inter".into(), "JetBrains Mono".into()]);
        });
    });
    assert!(
        cx.update(|cx| crate::theme::mono_font(cx))
            .fallbacks
            .is_none(),
        "a machine with no Nerd Font asks for no fallbacks"
    );
}

#[test]
fn a_thin_window_keeps_the_programs_size() {
    assert!(fits_program(80, 24));
    assert!(!fits_program(19, 24));
    assert!(!fits_program(80, 4));
    assert!(!fits_program(0, 0));
}

#[test]
fn a_point_falls_in_the_cell_it_is_over_and_stays_on_the_grid() {
    let step = px(10.);
    assert_eq!(cell_at(px(0.), step, 5), 0);
    assert_eq!(cell_at(px(9.9), step, 5), 0);
    assert_eq!(cell_at(px(10.), step, 5), 1);
    assert_eq!(cell_at(px(999.), step, 5), 4);
}

#[test]
fn a_plain_click_does_not_finish_a_selection() {
    assert!(!finishes_selection(1, false));
    assert!(finishes_selection(1, true));
    assert!(finishes_selection(2, false));
    assert!(finishes_selection(3, false));
}

#[test]
fn a_hovered_link_needs_the_modifier_and_a_link_cell() {
    let click = cell('x');
    let grid = Grid {
        lines: vec![vec![click; 4]],
        hyperlinks: vec![(0, 0..2, "https://example.com/".into())],
        ..Grid::default()
    };
    let inside = super::mouse::Spot { column: 1, row: 0 };
    let outside = super::mouse::Spot { column: 2, row: 0 };
    assert_eq!(
        hovered_link(&grid, inside, true).as_deref(),
        Some("https://example.com/")
    );
    assert_eq!(hovered_link(&grid, inside, false), None);
    assert_eq!(hovered_link(&grid, outside, true), None);
}

#[test]
fn a_cleared_copy_on_select_setting_uses_the_default() {
    assert!(copy_on_select_enabled(&serde_json::Value::Null));
    assert!(copy_on_select_enabled(&serde_json::json!(true)));
    assert!(!copy_on_select_enabled(&serde_json::json!(false)));
}
