use crate::theme::state::Families;
use gpui::{App, SharedString, px};
use kg_core::ThemeFile;
use kg_kit::component::{Theme, ThemeMode};

use super::palette::palette;
use kg_ui_shared::theme::REM_BASE;
#[cfg(test)]
pub(crate) use kg_ui_shared::theme::colors::{
    quiet_ink_of, terminal_ground_of, terminal_selection_of,
};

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
    let mut theme = kg_ui_shared::theme::colors::kit_theme(p, mode);
    theme.font_size = px(REM_BASE);
    theme.mono_font_size = px(f32::from(file.look.type_sizes.mono));
    theme.font_family = families.ui.clone();
    theme.mono_font_family = families.mono.clone();
    theme.radius = px(f32::from(file.look.radius.radius));
    theme.radius_lg = px(f32::from(file.look.radius.radius));
    theme.focus_ring = true;
    theme
}
