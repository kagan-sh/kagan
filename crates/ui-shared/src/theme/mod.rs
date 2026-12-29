use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    Animation, AnimationExt as _, AnyElement, App, ElementId, Font, FontFallbacks, Global, Hsla,
    IntoElement as _, Styled, Transformation, percentage, px,
};
use kg_domain::{Look, Palette};
use kg_kit::component::{ActiveTheme as _, Icon, ThemeMode};

pub mod colors;
pub mod palette;
pub mod tokens;

pub use colors::{
    Tone, added, cursor_color, quiet_ink, terminal_color, terminal_ground, terminal_selection,
};
pub use palette::token_color;
pub use tokens::{FOCUS_WIDTH, disabled_ink, fixed, scrim};

pub const MARK_IDLE: f32 = 4.;
pub const REM_BASE: f32 = 16.;
const REDRAW: Duration = Duration::from_millis(50);

/// The values portable views read from whatever owns the theme.
pub trait ThemeSource {
    fn palette(&self, cx: &App) -> Palette;
    fn look(&self, cx: &App) -> Look;
    fn mode(&self, cx: &App) -> ThemeMode;
    fn icon_fonts(&self, cx: &App) -> Option<FontFallbacks>;
}

struct ThemeProvider(Rc<dyn ThemeSource>);

impl Global for ThemeProvider {}

/// Installs the live theme source. Called once by the desktop shell after its theme state exists.
pub fn install(cx: &mut App, source: Rc<dyn ThemeSource>) {
    cx.set_global(ThemeProvider(source));
}

fn source(cx: &App) -> Option<&ThemeProvider> {
    cx.try_global::<ThemeProvider>()
}

pub fn palette(cx: &App) -> Palette {
    source(cx).map_or_else(palette::fallback, |provider| provider.0.palette(cx))
}

pub fn look(cx: &App) -> Look {
    source(cx).map_or_else(Look::default, |provider| provider.0.look(cx))
}

pub fn mode(cx: &App) -> ThemeMode {
    source(cx).map_or(ThemeMode::Dark, |provider| provider.0.mode(cx))
}

pub fn icon_fonts(cx: &App) -> Option<FontFallbacks> {
    source(cx).and_then(|provider| provider.0.icon_fonts(cx))
}

pub fn palette_tokens(cx: &App) -> Palette {
    palette(cx)
}

#[must_use]
pub fn ambient(period: Duration) -> Animation {
    let steps = usize::try_from(period.as_millis() / REDRAW.as_millis()).unwrap_or(1);
    Animation::new(period).repeat_synced().with_steps(steps)
}

pub fn turning(id: impl Into<ElementId>, icon: Icon, period: Duration) -> AnyElement {
    icon.with_animation(id, ambient(period), |icon, delta| {
        TURNING_MARKS.with(|drawn| drawn.set(drawn.get() + 1));
        icon.transform(Transformation::rotate(percentage(delta)))
    })
    .into_any_element()
}

thread_local! {
    static TURNING_MARKS: Cell<usize> = const { Cell::new(0) };
}

#[cfg(any(test, feature = "test"))]
pub fn turning_marks() -> usize {
    TURNING_MARKS.with(Cell::get)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpaceStep {
    Xs,
    Sm,
    Md,
    Lg,
    Xl,
    Xxl,
}

impl SpaceStep {
    #[must_use]
    pub fn value(self, space: kg_domain::Space) -> u16 {
        match self {
            Self::Xs => space.xs,
            Self::Sm => space.sm,
            Self::Md => space.md,
            Self::Lg => space.lg,
            Self::Xl => space.xl,
            Self::Xxl => space.xxl,
        }
    }
}

pub fn space(step: SpaceStep, cx: &App) -> f32 {
    f32::from(step.value(look(cx).space))
}

pub fn radius(cx: &App) -> f32 {
    f32::from(look(cx).radius.radius)
}

pub fn type_title(cx: &App) -> f32 {
    f32::from(look(cx).type_sizes.title)
}

pub fn type_body(cx: &App) -> f32 {
    f32::from(look(cx).type_sizes.body)
}

pub fn type_caption(cx: &App) -> f32 {
    f32::from(look(cx).type_sizes.caption)
}

pub fn type_display(cx: &App) -> f32 {
    f32::from(look(cx).type_sizes.display)
}

pub fn type_mono(cx: &App) -> f32 {
    f32::from(look(cx).type_sizes.mono)
}

/// The columns a mono line takes: a tab is four, a non-ASCII character two, and every other one,
/// measured against the same 0.8 of the mono size the review uses.
#[must_use]
pub fn mono_columns(text: &str) -> usize {
    text.chars()
        .map(|ch| {
            if ch == '\t' {
                4
            } else if ch.is_ascii() {
                1
            } else {
                2
            }
        })
        .sum()
}

pub fn mono_width(columns: usize, cx: &App) -> f32 {
    let columns = u16::try_from(columns).unwrap_or(u16::MAX);
    f32::from(columns) * f32::from(cx.theme().mono_font_size) * 0.8
}

pub fn row_height(cx: &App) -> f32 {
    f32::from(look(cx).row)
}

pub fn control_height(cx: &App) -> f32 {
    f32::from(look(cx).control)
}

pub trait TypeScale: Styled {
    fn type_title(self, cx: &App) -> Self {
        self.text_size(px(type_title(cx)))
    }

    fn type_caption(self, cx: &App) -> Self {
        self.text_size(px(type_caption(cx)))
    }

    fn type_body(self, cx: &App) -> Self {
        self.text_size(px(type_body(cx)))
    }

    fn type_display(self, cx: &App) -> Self {
        self.text_size(px(type_display(cx)))
    }
}

impl<E: Styled> TypeScale for E {}

/// The density-aware spacing steps, so a view never writes `gap(px(space(..)))` or `gap_2()`.
pub trait SpaceScale: Styled {
    fn gap_sm(self, cx: &App) -> Self {
        self.gap(px(space(SpaceStep::Sm, cx)))
    }

    fn p_xl(self, cx: &App) -> Self {
        self.p(px(space(SpaceStep::Xl, cx)))
    }

    fn px_sm(self, cx: &App) -> Self {
        self.px(px(space(SpaceStep::Sm, cx)))
    }
}

impl<E: Styled> SpaceScale for E {}

/// The window ground behind the lifted page and the thread list.
pub fn sky(cx: &App) -> Hsla {
    token_color(palette(cx).sky())
}

/// The monospace face, with installed Nerd Fonts after it for glyphs the face lacks, such as
/// the icons a shell prints.
pub fn mono_font(cx: &App) -> Font {
    let mut font = gpui::font(cx.theme().mono_font_family.clone());
    font.fallbacks = icon_fonts(cx);
    font
}

/// The serif face, reached only through the design layer's `display_serif` style.
#[must_use]
pub fn serif_font() -> Font {
    gpui::font("Instrument Serif")
}
