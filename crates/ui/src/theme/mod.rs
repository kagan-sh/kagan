use crate::theme::palette::token_color;
#[cfg(test)]
use std::cell::Cell;
use std::time::Duration;

use gpui::{
    Animation, AnimationExt as _, AnyElement, App, ElementId, Font, Hsla, IntoElement as _, Styled,
    Transformation, percentage, px,
};
use kg_kit::component::{ActiveTheme as _, Icon};

mod terminal;

pub(crate) const MARK_IDLE: f32 = 4.;
const REM_BASE: f32 = 16.;
const REDRAW: Duration = Duration::from_millis(50);

pub(crate) fn ambient(period: Duration) -> Animation {
    let steps = usize::try_from(period.as_millis() / REDRAW.as_millis()).unwrap_or(1);
    Animation::new(period).repeat_synced().with_steps(steps)
}

pub(crate) fn turning(id: impl Into<ElementId>, icon: Icon, period: Duration) -> AnyElement {
    icon.with_animation(id, ambient(period), |icon, delta| {
        #[cfg(test)]
        TURNING_MARKS.with(|drawn| drawn.set(drawn.get() + 1));
        icon.transform(Transformation::rotate(percentage(delta)))
    })
    .into_any_element()
}

#[cfg(test)]
thread_local! {
    static TURNING_MARKS: Cell<usize> = const { Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn turning_marks() -> usize {
    TURNING_MARKS.with(Cell::get)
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

pub(crate) use crate::theme::state::look;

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
    let mode = if state.mode == kg_kit::component::ThemeMode::Dark {
        "dark"
    } else {
        "light"
    };
    (state.applied_name().to_owned(), mode, state.density.id())
}

/// The monospace face, with installed Nerd Fonts after it for glyphs the face lacks, such as
/// the icons a shell prints.
pub(crate) fn mono_font(cx: &App) -> Font {
    let mut font = gpui::font(cx.theme().mono_font_family.clone());
    font.fallbacks = ThemeState::global(cx).read(cx).icon_fonts().cloned();
    font
}

/// The serif face, reached only through the design layer's `display_serif` style.
pub(crate) fn serif_font() -> Font {
    gpui::font("Instrument Serif")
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
        kg_core::log::error(format_args!("the bundled fonts could not load: {error}"));
    }
}

mod catalog;
mod colors;
pub(super) mod palette;
mod tokens;
pub(crate) mod watch;

pub(crate) use tokens::{FOCUS_WIDTH, disabled_ink, fixed, scrim};

pub(crate) use crate::theme::state::Families;
pub(crate) use crate::theme::state::{CatalogEntry, Density, Notice, Source, ThemeState};
#[cfg(test)]
use crate::theme::watch::read_user;
#[cfg(test)]
pub(crate) use catalog::follow_system;
#[cfg(test)]
pub(crate) use catalog::set_look_for_test;
pub(crate) use catalog::{copy_id, follow_plugins, init_in, new_theme, swatches, watch_system};
#[cfg(all(test, unix))]
pub(crate) use colors::brand_color;
#[cfg(test)]
use colors::config;
pub(crate) use colors::{
    Tone, added, cursor_color, quiet_ink, terminal_color, terminal_ground, terminal_selection,
};
#[cfg(test)]
use kg_domain::ThemeFile;
#[cfg(test)]
use kg_kit::component::ThemeMode;
#[cfg(test)]
use palette::{FJORD_DARK, FJORD_LIGHT, builtins, default_theme, fjord, palette};
mod state;
#[cfg(test)]
mod tests;
