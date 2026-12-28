#![expect(
    clippy::disallowed_methods,
    reason = "temporary W0-B allowlist: theme converts core colors until W2/W5 replaces the palette"
)]
use crate::theme::state::Families;
use std::time::Duration;

use gpui::{App, Hsla, IntoElement, ParentElement as _, SharedString, Styled as _, div, px, rgb};
use kg_domain::{Color, ThemeFile};
use kg_kit::component::{ActiveTheme as _, Icon, Theme, ThemeMode};
use kg_kit::icons::IconName;

use super::ThemeState;
use super::palette::palette;
use super::terminal;
use crate::theme::palette::token_color;
use crate::theme::{MARK_IDLE, REM_BASE, turning};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shape {
    Spinner,
    Dot,
    Glyph(IconName),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tone {
    Busy,
    Waiting,
    Needs,
    Failed,
    Done,
    Idle,
    Ended,
}

impl Tone {
    pub(crate) fn word(self) -> &'static str {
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
    pub(crate) fn color(self, cx: &App) -> Hsla {
        let state = ThemeState::global(cx);
        let p = &state.read(cx).palette;
        token_color(match self {
            Self::Busy | Self::Done => p.working,
            Self::Needs => p.needs,
            Self::Failed => p.failed,
            Self::Waiting | Self::Idle | Self::Ended => p.idle,
        })
    }

    pub(crate) fn shape(self) -> Shape {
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

    pub(crate) fn mark(self, cx: &App) -> gpui::AnyElement {
        use gpui::px;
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

pub(crate) fn added(cx: &App) -> Hsla {
    let state = ThemeState::global(cx);
    token_color(state.read(cx).palette.added())
}

// The kit paints a selection at up to 30%, which takes the muted ink under 4.5:1 in both modes;
// metadata text takes a step toward the ink, so it still reads while the wash is over it.
pub(crate) fn quiet_ink(cx: &App) -> Hsla {
    token_color(quiet_ink_of(&ThemeState::global(cx).read(cx).palette))
}

// 65% muted and 35% ink: the step that keeps the text at 4.5:1 on the kit's 30% selection wash.
pub(super) fn quiet_ink_of(palette: &kg_domain::Palette) -> Color {
    let channel = |shift: u32| {
        let value = |color: Color| (color.rgb() >> shift) & 0xff;
        (value(palette.muted) * 65 + value(palette.ink) * 35) / 100
    };
    Color::new(channel(16) << 16 | channel(8) << 8 | channel(0))
}

// A terminal's fill is its own theme set in each mode; its own foreground wash keeps the output's
// colours untinted, where the accent would hue them, so a terminal block selects in that instead.
pub(crate) fn terminal_selection(cx: &App) -> Hsla {
    terminal_selection_of(&ThemeState::global(cx).read(cx).palette.terminal())
}

pub(super) fn terminal_selection_of(terminal: &kg_domain::TerminalColors) -> Hsla {
    token_color(terminal.fg).alpha(0.28)
}

pub(crate) fn terminal_color(color: kg_domain::GridColor, cx: &App) -> Hsla {
    let state = ThemeState::global(cx);
    let terminal = state.read(cx).palette.terminal();
    match color {
        kg_domain::GridColor::Foreground => token_color(terminal.fg),
        kg_domain::GridColor::Background => token_color(terminal.bg),
        kg_domain::GridColor::Ansi(name) => token_color(terminal::ansi(&terminal, name)),
        kg_domain::GridColor::Rgb(r, g, b) => rgb(u32::from_be_bytes([0, r, g, b])).into(),
    }
}

/// The ground a full-page terminal paints on: the page's own `bg` in both modes.
///
/// The terminal's `bg` fills a chat's command block, not the page: a light theme's set is light,
/// and a dark theme's sits within a hair of `sky`, which would leave the lifted page reading as an
/// extension of the window ground. The page's `bg` carries it in either mode, so the page still
/// reads against `sky` and its hairline stays visible on every side.
pub(crate) fn terminal_ground(cx: &App) -> Hsla {
    let state = ThemeState::global(cx);
    token_color(terminal_ground_of(&state.read(cx).palette))
}

pub(super) fn terminal_ground_of(palette: &kg_domain::Palette) -> Color {
    palette.bg
}

#[cfg(all(test, unix))]
pub(crate) fn brand_color(cx: &App) -> Hsla {
    let state = ThemeState::global(cx);
    token_color(state.read(cx).palette.accent)
}

pub(crate) fn cursor_color(cx: &App) -> Hsla {
    let state = ThemeState::global(cx);
    token_color(state.read(cx).palette.terminal().cursor)
}

impl Default for Families {
    fn default() -> Self {
        Self {
            ui: SharedString::from("Inter"),
            mono: SharedString::from("JetBrains Mono"),
        }
    }
}

pub(super) fn apply(file: &ThemeFile, mode: ThemeMode, families: &Families, cx: &mut App) {
    Theme::install(cx, config(file, mode, families));
}

pub(super) fn config(file: &ThemeFile, mode: ThemeMode, families: &Families) -> Theme {
    let p = palette(file, mode);
    let ink = token_color(p.ink);
    let surface = token_color(p.surface);
    let raised = token_color(p.raised);
    let line = token_color(p.line);
    let bg = token_color(p.bg);
    let mut theme = Theme::default();
    theme.mode = mode;
    theme.transparent = Hsla::transparent_black();
    theme.overlay = bg.opacity(super::tokens::SCRIM_ALPHA);
    theme.background = bg;
    theme.foreground = ink;
    theme.border = line;
    theme.muted = surface;
    theme.muted_foreground = token_color(p.muted);
    // The kit's accent role is the raised swatch; the brand colour lives in design::brand.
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
    theme.font_size = px(REM_BASE);
    theme.mono_font_size = px(f32::from(file.look.type_sizes.mono));
    theme.font_family = families.ui.clone();
    theme.mono_font_family = families.mono.clone();
    theme.radius = px(f32::from(file.look.radius.radius));
    theme.radius_lg = px(f32::from(file.look.radius.radius));
    theme.shadow = true;
    theme.focus_ring = true;
    theme
}
