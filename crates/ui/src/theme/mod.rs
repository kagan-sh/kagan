use gpui::App;

pub(crate) const TRAFFIC_LIGHT_INSET: f32 = 80.;
pub(crate) const ABOUT_TRAFFIC_LIGHT_INSET: f32 = 9.;
pub(crate) const TRAFFIC_LIGHT_X: f32 = 16.;
pub(crate) const TRAFFIC_LIGHT_Y: f32 = 20.;

pub(crate) use kg_ui_shared::theme::colors::Tone;
#[cfg(test)]
pub(crate) use kg_ui_shared::theme::terminal_selection;
pub(crate) use kg_ui_shared::theme::{
    FOCUS_WIDTH, SpaceScale, SpaceStep, TypeScale, added, control_height, disabled_ink, fixed,
    mono_columns, mono_font, mono_width, radius, row_height, sky, space, terminal_color, type_body,
    type_caption, type_mono, type_title,
};
#[cfg(test)]
pub(crate) use kg_ui_shared::theme::{look, turning_marks};

mod catalog;
mod colors;
pub(super) mod palette;
mod state;
pub(crate) mod watch;

#[cfg(feature = "desktop")]
pub(crate) use crate::theme::state::Families;
pub(crate) use crate::theme::state::{CatalogEntry, Density, Notice, Source, ThemeState};
#[cfg(test)]
use crate::theme::watch::read_user;
#[cfg(test)]
pub(crate) use catalog::follow_system;
#[cfg(test)]
pub(crate) use catalog::set_look_for_test;
pub(crate) use catalog::{copy_id, init_in, swatches, watch_system};
#[cfg(feature = "desktop")]
pub(crate) use catalog::{follow_plugins, new_theme};
#[cfg(test)]
use colors::config;
#[cfg(test)]
use kg_core::ThemeFile;
#[cfg(test)]
use kg_kit::component::ThemeMode;
#[cfg(test)]
pub(crate) use palette::token_color;
#[cfg(test)]
use palette::{FJORD_DARK, FJORD_LIGHT, builtins, default_theme, fjord, palette};
#[cfg(test)]
mod tests;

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
