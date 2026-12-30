#![expect(
    clippy::disallowed_methods,
    reason = "shared theme converts palette hex colors into GPUI colors"
)]
use std::time::Duration;

use gpui::{App, Hsla, IntoElement as _, ParentElement as _, Styled as _, div, px, rgb};
use kg_domain::{Ansi, Color, Palette, TerminalColors};
use kg_kit::component::{ActiveTheme as _, Icon, Theme, ThemeMode};
use kg_kit::icons::IconName;

use super::tokens::SCRIM_ALPHA;
use super::{MARK_IDLE, palette, token_color, turning};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Spinner,
    Dot,
    Glyph(IconName),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Busy,
    Waiting,
    Needs,
    Failed,
    Done,
    Idle,
    Ended,
}

impl Tone {
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Busy => "busy",
            Self::Waiting => "waiting",
            Self::Needs => "needs you",
            Self::Failed => "failed",
            Self::Done => "done",
            Self::Idle => "idle",
            Self::Ended => "ended",
        }
    }

    pub fn color(self, cx: &App) -> Hsla {
        let palette = palette(cx);
        token_color(match self {
            Self::Busy | Self::Done => palette.working,
            Self::Needs => palette.needs,
            Self::Failed => palette.failed,
            Self::Waiting | Self::Idle | Self::Ended => palette.idle,
        })
    }

    #[must_use]
    pub fn shape(self) -> Shape {
        match self {
            Self::Busy => Shape::Spinner,
            Self::Waiting => Shape::Glyph(IconName::Clock),
            Self::Needs => Shape::Glyph(IconName::CircleAlert),
            Self::Failed => Shape::Glyph(IconName::OctagonX),
            Self::Done => Shape::Glyph(IconName::Check),
            Self::Idle => Shape::Dot,
            Self::Ended => Shape::Glyph(IconName::Minus),
        }
    }

    pub fn mark(self, cx: &App) -> gpui::AnyElement {
        use kg_kit::component::Sizable as _;
        let color = self.color(cx);
        match self.shape() {
            Shape::Spinner if cx.reduce_motion() => div()
                .child(
                    Icon::new(IconName::Loader)
                        .xsmall()
                        .text_color(cx.theme().foreground),
                )
                .into_any_element(),
            Shape::Spinner => div()
                .child(turning(
                    "busy-spin",
                    Icon::new(IconName::Loader)
                        .xsmall()
                        .text_color(cx.theme().foreground),
                    Duration::from_millis(800),
                ))
                .into_any_element(),
            Shape::Dot => div()
                .size(px(MARK_IDLE))
                .rounded_full()
                .bg(color)
                .into_any_element(),
            Shape::Glyph(glyph) => div()
                .text_color(color)
                .child(Icon::new(glyph).small())
                .into_any_element(),
        }
    }
}

pub fn added(cx: &App) -> Hsla {
    token_color(palette(cx).added())
}

pub fn quiet_ink(cx: &App) -> Hsla {
    token_color(quiet_ink_of(&palette(cx)))
}

#[must_use]
pub fn quiet_ink_of(palette: &Palette) -> Color {
    let channel = |shift: u32| {
        let value = |color: Color| (color.rgb() >> shift) & 0xff;
        (value(palette.muted) * 65 + value(palette.ink) * 35) / 100
    };
    Color::new(channel(16) << 16 | channel(8) << 8 | channel(0))
}

pub fn terminal_selection(cx: &App) -> Hsla {
    terminal_selection_of(&palette(cx).terminal())
}

#[must_use]
pub fn terminal_selection_of(terminal: &TerminalColors) -> Hsla {
    token_color(terminal.fg).alpha(0.28)
}

pub fn terminal_color(color: kg_domain::GridColor, cx: &App) -> Hsla {
    let terminal = palette(cx).terminal();
    match color {
        kg_domain::GridColor::Foreground => token_color(terminal.fg),
        kg_domain::GridColor::Background => token_color(terminal.bg),
        kg_domain::GridColor::Ansi(name) => token_color(ansi(&terminal, name)),
        kg_domain::GridColor::Rgb(r, g, b) => rgb(u32::from_be_bytes([0, r, g, b])).into(),
    }
}

pub fn terminal_ground(cx: &App) -> Hsla {
    token_color(terminal_ground_of(&palette(cx)))
}

#[must_use]
pub fn terminal_ground_of(palette: &Palette) -> Color {
    palette.bg
}

pub fn cursor_color(cx: &App) -> Hsla {
    token_color(palette(cx).terminal().cursor)
}

#[must_use]
pub fn ansi(colors: &TerminalColors, name: Ansi) -> Color {
    match name {
        Ansi::Black => colors.black,
        Ansi::Red => colors.red,
        Ansi::Green => colors.green,
        Ansi::Yellow => colors.yellow,
        Ansi::Blue => colors.blue,
        Ansi::Magenta => colors.magenta,
        Ansi::Cyan => colors.cyan,
        Ansi::White => colors.white,
        Ansi::BrightBlack => colors.bright_black,
        Ansi::BrightRed => colors.bright_red,
        Ansi::BrightGreen => colors.bright_green,
        Ansi::BrightYellow => colors.bright_yellow,
        Ansi::BrightBlue => colors.bright_blue,
        Ansi::BrightMagenta => colors.bright_magenta,
        Ansi::BrightCyan => colors.bright_cyan,
        Ansi::BrightWhite => colors.bright_white,
    }
}

#[must_use]
pub fn kit_theme(p: &Palette, mode: ThemeMode) -> Theme {
    let ink = token_color(p.ink);
    let surface = token_color(p.surface);
    let raised = token_color(p.raised);
    let line = token_color(p.line);
    let bg = token_color(p.bg);
    let mut theme = Theme::default();
    theme.mode = mode;
    theme.transparent = Hsla::transparent_black();
    theme.overlay = bg.opacity(SCRIM_ALPHA);
    theme.background = bg;
    theme.foreground = ink;
    theme.border = line;
    theme.muted = surface;
    theme.muted_foreground = token_color(p.muted);
    theme.accent = raised;
    theme.accent_foreground = ink;
    theme.action = token_color(p.action.unwrap_or(p.ink));
    theme.primary = ink;
    theme.primary_foreground = token_color(p.primary_foreground);
    theme.secondary = raised;
    theme.secondary_foreground = ink;
    theme.danger = token_color(p.failed);
    theme.danger_foreground = bg;
    theme.warning = token_color(p.needs);
    theme.warning_foreground = bg;
    theme.success = token_color(p.working);
    theme.info = ink;
    theme.popover = raised;
    theme.popover_foreground = ink;
    theme.list_hover = token_color(p.hover.unwrap_or(p.raised));
    theme.list_active = raised;
    theme.blue = token_color(p.working);
    theme.list_highlight_foreground = theme.blue;
    theme.sidebar = surface;
    theme.sidebar_foreground = ink;
    theme.sidebar_accent = raised;
    theme.group_box = surface;
    theme.selection = token_color(p.selection());
    theme.input = token_color(p.input());
    theme.ring = ink;
    theme.caret = ink;
    theme.link = ink;
    theme.link_hover = ink;
    theme.link_active = ink;
    theme.scrollbar = surface;
    theme.scrollbar_thumb = token_color(p.muted);
    theme.scrollbar_thumb_hover = line;
    theme.tab_bar_segmented = surface;
    theme.table = bg;
    theme.table_head = surface;
    theme.table_head_foreground = ink;
    theme.table_hover = raised;
    theme.table_row_border = line;
    theme
}
