use crate::theme::state::Families;
use gpui::{App, Hsla, SharedString, px};
use kg_core::ThemeFile;
use kg_kit::component::{Theme, ThemeMode};

use super::palette::palette;
use kg_ui_shared::theme::REM_BASE;
#[cfg(test)]
pub(crate) use kg_ui_shared::theme::colors::{
    quiet_ink_of, terminal_ground_of, terminal_selection_of,
};
use kg_ui_shared::theme::palette::token_color;
use kg_ui_shared::theme::tokens::SCRIM_ALPHA;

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
    theme.overlay = bg.opacity(SCRIM_ALPHA);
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
