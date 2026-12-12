#[cfg(test)]
use std::cell::Cell;
use std::time::Duration;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{Animation, App, Font, Hsla, Styled, ease_in_out, px, rgb};
use kg_domain::Color;

mod terminal;

pub(crate) const MARK_IDLE: f32 = 4.;
const REM_BASE: f32 = 16.;

/// The busy mark takes its angle from the window's shared clock, so a row rebuilt in the middle of
/// a turn keeps that turn instead of starting again at the top.
pub(crate) fn spin() -> Animation {
    Animation::new(Duration::from_secs_f64(0.8))
        .repeat_synced()
        .with_easing(ease_in_out)
}

// The phase each drawn working seal reported, 0 at the top of its turn, so a test can watch it turn.
#[cfg(test)]
thread_local! {
    static WORKING_SEAL_PHASE: Cell<Option<f32>> = const { Cell::new(None) };
}

#[cfg(test)]
pub(crate) fn drew_working_seal(phase: f32) {
    WORKING_SEAL_PHASE.with(|drawn| drawn.set(Some(phase)));
}

#[cfg(all(test, unix))]
pub(crate) fn working_seal_phase() -> Option<f32> {
    WORKING_SEAL_PHASE.with(Cell::get)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SpaceStep {
    Xs,
    Sm,
    Md,
    Lg,
    Xl,
    Xxl,
}

pub(crate) use catalog::look;

pub(crate) fn space(step: SpaceStep, cx: &App) -> f32 {
    let space = look(cx).space;
    f32::from(match step {
        SpaceStep::Xs => space.xs,
        SpaceStep::Sm => space.sm,
        SpaceStep::Md => space.md,
        SpaceStep::Lg => space.lg,
        SpaceStep::Xl => space.xl,
        SpaceStep::Xxl => space.xxl,
    })
}

pub(crate) fn radius(cx: &App) -> f32 {
    f32::from(look(cx).radius.radius)
}

pub(crate) fn type_title(cx: &App) -> f32 {
    f32::from(look(cx).type_sizes.title)
}

pub(crate) fn type_body(cx: &App) -> f32 {
    f32::from(look(cx).type_sizes.body)
}

pub(crate) fn type_caption(cx: &App) -> f32 {
    f32::from(look(cx).type_sizes.caption)
}

pub(crate) fn type_display(cx: &App) -> f32 {
    f32::from(look(cx).type_sizes.display)
}

pub(crate) fn type_mono(cx: &App) -> f32 {
    f32::from(look(cx).type_sizes.mono)
}

/// The columns a mono line takes: a tab is four, a non-ASCII character two, and every other one,
/// measured against the same 0.8 of the mono size the review uses.
pub(crate) fn mono_columns(text: &str) -> usize {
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

pub(crate) fn mono_width(columns: usize, cx: &App) -> f32 {
    let columns = u16::try_from(columns).unwrap_or(u16::MAX);
    f32::from(columns) * f32::from(cx.theme().mono_font_size) * 0.8
}

pub(crate) fn row_height(cx: &App) -> f32 {
    f32::from(look(cx).row)
}

pub(crate) fn control_height(cx: &App) -> f32 {
    f32::from(look(cx).control)
}

pub(crate) trait TypeScale: Styled {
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
pub(crate) trait SpaceScale: Styled {
    fn gap_sm(self, cx: &App) -> Self {
        self.gap(px(space(SpaceStep::Sm, cx)))
    }

    fn gap_xl(self, cx: &App) -> Self {
        self.gap(px(space(SpaceStep::Xl, cx)))
    }

    fn p_xl(self, cx: &App) -> Self {
        self.p(px(space(SpaceStep::Xl, cx)))
    }

    fn px_sm(self, cx: &App) -> Self {
        self.px(px(space(SpaceStep::Sm, cx)))
    }

    fn h_control(self, cx: &App) -> Self {
        self.h(px(control_height(cx)))
    }

    fn min_h_row(self, cx: &App) -> Self {
        self.min_h(px(row_height(cx)))
    }
}

impl<E: Styled> SpaceScale for E {}

/// The palette the window paints with, for the one page that shows every token.
pub(crate) fn palette_tokens(cx: &App) -> kg_domain::Palette {
    ThemeState::global(cx).read(cx).palette.clone()
}

/// The window ground behind the lifted page and the thread list.
pub(crate) fn sky(cx: &App) -> Hsla {
    token_color(ThemeState::global(cx).read(cx).palette.sky())
}

/// The live theme's name, the mode it resolved to, and the chosen density.
pub(crate) fn theme_summary(cx: &App) -> (String, &'static str, &'static str) {
    let state = ThemeState::global(cx);
    let state = state.read(cx);
    let mode = if state.mode == gpui_kit::component::ThemeMode::Dark {
        "dark"
    } else {
        "light"
    };
    (state.applied_name().to_owned(), mode, state.density.id())
}

/// The monospace face, with installed Nerd Fonts after it for glyphs the face lacks, such as
/// the icons a shell prints.
pub(crate) fn mono_font(cx: &App) -> Font {
    let mut font = gpui_kit::font(cx.theme().mono_font_family.clone());
    font.fallbacks = ThemeState::global(cx).read(cx).icon_fonts().cloned();
    font
}

/// The serif face, reached only through the design layer's `display_serif` style.
pub(crate) fn serif_font() -> Font {
    gpui_kit::font("Instrument Serif")
}

pub(crate) fn load_fonts(cx: &mut App) {
    use std::borrow::Cow;
    use std::sync::atomic::{AtomicBool, Ordering};
    static LOADED: AtomicBool = AtomicBool::new(false);
    if LOADED.swap(true, Ordering::SeqCst) {
        return;
    }
    let regular = include_bytes!("../../../../assets/fonts/Inter-Regular.ttf");
    let semibold = include_bytes!("../../../../assets/fonts/Inter-SemiBold.ttf");
    let mono = include_bytes!("../../../../assets/fonts/JetBrainsMono-Regular.ttf");
    let mono_bold = include_bytes!("../../../../assets/fonts/JetBrainsMono-Bold.ttf");
    let serif = include_bytes!("../../../../assets/fonts/InstrumentSerif-Italic.ttf");
    if let Err(error) = cx.text_system().add_fonts(vec![
        Cow::Borrowed(regular.as_slice()),
        Cow::Borrowed(semibold.as_slice()),
        Cow::Borrowed(mono.as_slice()),
        Cow::Borrowed(mono_bold.as_slice()),
        Cow::Borrowed(serif.as_slice()),
    ]) {
        eprintln!("kg: the bundled fonts could not load: {error}");
    }
}

pub(crate) fn token_color(color: Color) -> Hsla {
    rgb(color.rgb()).into()
}

mod catalog;
mod colors;
mod palette;
mod tokens;

pub(crate) use tokens::{FOCUS_WIDTH, disabled_ink, fixed, scrim};

#[cfg(test)]
pub(crate) use catalog::follow_system;
#[cfg(test)]
use catalog::read_user;
#[cfg(test)]
pub(crate) use catalog::set_look_for_test;
pub(crate) use catalog::{
    CatalogEntry, Density, Notice, Source, ThemeState, copy_id, follow_plugins, init_in, new_theme,
    swatches, watch_system,
};
#[cfg(all(test, unix))]
pub(crate) use colors::brand_color;
#[cfg(test)]
use colors::config;
pub(crate) use colors::{
    Families, Tone, added, cursor_color, quiet_ink, terminal_color, terminal_ground,
    terminal_selection,
};
#[cfg(test)]
use gpui_kit::component::ThemeMode;
#[cfg(test)]
use kg_domain::ThemeFile;
#[cfg(test)]
use palette::{FJORD_DARK, FJORD_LIGHT, builtins, default_theme, fjord, palette};
#[cfg(test)]
mod tests;
