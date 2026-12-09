use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::highlighter::{HighlightTheme, HighlightThemeStyle};
use gpui_kit::component::{
    ActiveTheme as _, Icon, Theme, ThemeConfig, ThemeConfigColors, ThemeMode,
};
use gpui_kit::{
    AnimationExt as _, App, Hsla, IntoElement, ParentElement as _, SharedString, Styled as _,
    Transformation, div, percentage, rgb,
};
use kg_domain::{Color, ThemeFile, Thread, ThreadStatus};

use super::ThemeState;
use super::palette::palette;
use super::terminal;
use crate::theme::{MARK_IDLE, REM_BASE, spin, token_color};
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
    pub(crate) fn of(thread: &Thread, busy: bool, ended: bool, asked: bool) -> Self {
        let needs = thread.unread() || asked;
        match thread.status {
            // A turn held on a permission request is not working, even while its turn stays open.
            ThreadStatus::Starting | ThreadStatus::Active if asked => Self::Needs,
            ThreadStatus::Stopping => Self::Busy,
            ThreadStatus::Starting | ThreadStatus::Active if busy => Self::Busy,
            ThreadStatus::Error => Self::Failed,
            ThreadStatus::Starting
            | ThreadStatus::Active
            | ThreadStatus::Pending
            | ThreadStatus::Idle
                if needs =>
            {
                Self::Needs
            }
            ThreadStatus::Starting
            | ThreadStatus::Active
            | ThreadStatus::Pending
            | ThreadStatus::Idle
                if thread.mark == kg_domain::ThreadMark::Done =>
            {
                Self::Done
            }
            ThreadStatus::Idle if ended => Self::Ended,
            ThreadStatus::Starting
            | ThreadStatus::Active
            | ThreadStatus::Pending
            | ThreadStatus::Idle => Self::Idle,
        }
    }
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

    pub(crate) fn mark(self, cx: &App) -> gpui_kit::AnyElement {
        use gpui_kit::component::Sizable as _;
        use gpui_kit::px;
        let color = self.color(cx);
        match self.shape() {
            Shape::Spinner => div()
                .child(
                    Icon::new(IconName::Loader)
                        .xsmall()
                        .text_color(cx.theme().foreground)
                        .with_animation("busy-spin", spin(), |icon, delta| {
                            icon.transform(Transformation::rotate(percentage(delta)))
                        }),
                )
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

pub(crate) fn terminal_color(color: kg_core::Color, cx: &App) -> Hsla {
    let state = ThemeState::global(cx);
    let terminal = state.read(cx).palette.terminal();
    match color {
        kg_core::Color::Foreground => token_color(terminal.fg),
        kg_core::Color::Background => token_color(terminal.bg),
        kg_core::Color::Ansi(name) => token_color(terminal::ansi(&terminal, name)),
        kg_core::Color::Rgb(r, g, b) => rgb(u32::from_be_bytes([0, r, g, b])).into(),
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

pub(super) fn highlight(file: &ThemeFile, mode: ThemeMode) -> Arc<HighlightTheme> {
    let chosen = file.highlight.as_ref().and_then(|highlight| match mode {
        ThemeMode::Light => highlight.light.as_ref(),
        ThemeMode::Dark => highlight.dark.as_ref(),
    });
    chosen
        .and_then(|value| serde_json::from_value(value.clone()).ok())
        .map_or_else(
            || match mode {
                ThemeMode::Light => HighlightTheme::default_light(),
                ThemeMode::Dark => HighlightTheme::default_dark(),
            },
            Arc::new,
        )
}

/// The families the window draws with: the UI text, and the mono text (terminal, code and diffs).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Families {
    pub(crate) ui: SharedString,
    pub(crate) mono: SharedString,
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
    let config = Rc::new(config(file, mode, families));
    Theme::update(cx, |theme| theme.apply_config(&config));
}

pub(super) fn config(file: &ThemeFile, mode: ThemeMode, families: &Families) -> ThemeConfig {
    let p = palette(file, mode);
    let hex = |c: Color| Some(SharedString::from(c.hex()));
    let mut colors = ThemeConfigColors::default();
    macro_rules! project {
        ($color:expr => $($field:ident),+ $(,)?) => { $(colors.$field = hex($color);)+ };
    }
    project!(p.bg => background, list, table);
    project!(p.surface => muted, sidebar, popover, tab, tab_active, tab_bar, title_bar,
        status_bar, accordion, group_box, description_list_label, list_head, table_head,
        table_foot, scrollbar, tab_bar_segmented);
    project!(p.raised => secondary, secondary_hover, accent, list_active, list_active_border,
        list_even, sidebar_accent, button, button_hover, table_active,
        table_active_border, table_even, table_hover, skeleton);
    project!(p.selection() => selection);
    project!(p.ink => foreground, secondary_foreground, accent_foreground, sidebar_foreground,
        sidebar_accent_foreground, popover_foreground, tab_active_foreground,
        group_box_foreground, group_box_title_foreground, description_list_label_foreground,
        button_foreground, table_head_foreground, table_foot_foreground);
    project!(p.muted => muted_foreground, tab_foreground, scrollbar_thumb);
    project!(p.line => border, secondary_active, sidebar_border, title_bar_border,
        status_bar_border, window_border, button_active, table_row_border, chart_grid,
        scrollbar_thumb_hover);
    project!(p.input() => input);
    project!(p.hover.unwrap_or(p.raised) => list_hover);
    project!(p.muted => switch);
    project!(p.bg => switch_thumb);
    project!(p.ink => primary, primary_hover, primary_active);
    project!(p.bg => primary_foreground);
    // The one commit button per screen takes the theme's action fill and its `primaryForeground`
    // label; the `primary` ink stays the switch's fill (decision 298).
    project!(p.action.unwrap_or(p.ink) => button_primary, button_primary_hover, button_primary_active);
    project!(p.primary_foreground => button_primary_foreground);
    project!(p.ink => ring, caret, link, link_hover, link_active, drag_border, drop_target,
        progress_bar, sidebar_primary, slider_bar, slider_thumb, info, info_hover, info_active);
    project!(p.primary_foreground => sidebar_primary_foreground, info_foreground);
    project!(p.needs => warning, warning_hover, warning_active);
    project!(p.failed => danger, danger_hover, danger_active, chart_bearish);
    project!(p.working => success, success_hover, success_active, chart_bullish);
    project!(p.bg => warning_foreground, danger_foreground, success_foreground);
    colors.overlay = Some(format!("{}cc", p.bg.hex()).into());
    let syntax = highlight(file, mode);
    let mut highlight = HighlightThemeStyle::default();
    highlight.status.clone_from(&syntax.style.status);
    highlight.syntax.clone_from(&syntax.style.syntax);
    let mut config = ThemeConfig::default();
    config.name = file.name.clone().into();
    config.mode = mode;
    config.font_size = Some(REM_BASE);
    config.mono_font_size = Some(f32::from(file.look.type_sizes.mono));
    config.font_family = Some(families.ui.clone());
    config.mono_font_family = Some(families.mono.clone());
    config.radius = Some(usize::from(file.look.radius.radius));
    config.radius_lg = Some(usize::from(file.look.radius.radius));
    config.shadow = Some(false);
    config.highlight = Some(highlight);
    config.colors = colors;
    config
}
