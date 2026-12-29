use gpui::{App, Hsla};
use kg_domain::Color;

use crate::theme::palette::token_color;

pub mod fixed {
    pub const HAIRLINE: f32 = 1.;
    pub const GAP_TIGHT: f32 = 2.;
    pub const GAP_ICON: f32 = 6.;
    pub const CHILD_INDENT: f32 = 24.;
    pub const BAR_HEIGHT: f32 = 36.;
    pub const KEY_ROW: f32 = 36.;
    #[cfg(feature = "desktop")]
    pub const TRAFFIC_LIGHT_INSET: f32 = 80.;
    pub const PAGE_INSET: f32 = 8.;
    pub const HEADER_HEIGHT: f32 = 36.;
    pub const HEADER_PROJECT: f32 = 240.;

    pub const ROW_TITLE_FLOOR: f32 = 160.;
    pub const MOVE_NAME: f32 = 400.;
    pub const MOVE_HEADING_CHARS: usize = 28;
    pub const CORNER_STEP: f32 = 0.5;
    pub const SCROLL_GUTTER: f32 = 6.;
    pub const SCROLL_THUMB: f32 = 2.;
    pub const SCROLL_EDGE: f32 = 1.;
    pub const LIST_OVERSCAN: usize = 3;
    pub const SCROLL_THUMB_HOVER: f32 = 3.;
    pub const BAR_DOOR: f32 = 24.;
    pub const BAR_GATE: f32 = 32.;
    pub const FORM_CONTROL_HEIGHT: f32 = 32.;
    pub const SHELF_MAX: f32 = 320.;
    pub const SHELF_ROWS: f32 = 8.;
    pub const BRANCH_MENU: f32 = 340.;
    pub const ICON_SLOT: f32 = 24.;
    pub const MARK_SLOT: f32 = 16.;
    pub const PILL: f32 = 20.;
    pub const RULE_HEIGHT: f32 = 16.;
    pub const KIND_COLUMN: f32 = 12.;
    pub const TILE_MIN: f32 = 140.;
    pub const NUMBER_FIELD: f32 = 48.;
    pub const EMPTY_MARK: f32 = 40.;
    pub const WELCOME_MARK: f32 = 160.;
    pub const FORM_MARK: f32 = 84.;
    pub const PROGRAM_SEAL: f32 = 48.;
    pub const PROGRAM_MARK: f32 = 20.;
    pub const PROGRAM_CELL: f32 = 84.;
    pub const PROGRAM_CELL_HEIGHT: f32 = 72.;
    pub const PROGRAM_MENU: f32 = 300.;
    pub const PROGRAM_ROW_SEAL: f32 = 16.;
    pub const PROGRAM_ROW_MARK: f32 = 12.;
    pub const PROGRAM_DETAIL: f32 = 120.;
    pub const PROGRAM_ACTION: f32 = 24.;
    pub const MARK_FADE: f32 = 0.58;
    pub const EMPTY_LINE: f32 = 360.;
    #[cfg(feature = "desktop")]
    pub const PROTOTYPE_HEIGHT: f32 = 360.;
    #[cfg(feature = "desktop")]
    pub const PROTOTYPE_BYTES: usize = 64 * 1024;
    #[cfg(feature = "desktop")]
    pub const PROTOTYPE_WARM: usize = 3;
    pub const MENU_LABEL: f32 = 476.;
    pub const QUESTION_BODY: f32 = 320.;
    pub const CHOICE_RADIO: f32 = 14.;
    pub const CHOICE_DOT: f32 = 6.;
    pub const ABOUT_WIDTH: f32 = 360.;
    pub const ABOUT_HEIGHT: f32 = 368.;
    pub const ABOUT_ICON: f32 = 96.;
    pub const ABOUT_PAD: f32 = 24.;
}

pub const FOCUS_WIDTH: f32 = 2.;

pub const SCRIM_ALPHA: f32 = 0.6;

pub fn disabled_ink(cx: &App) -> Hsla {
    let palette = crate::theme::palette(cx);
    token_color(blend(palette.muted, palette.bg, 60, 40))
}

pub fn scrim(cx: &App) -> Hsla {
    token_color(crate::theme::palette(cx).bg).alpha(SCRIM_ALPHA)
}

/// # Panics
///
/// Panics when the two weights do not add up to 100.
#[must_use]
pub fn blend(first: Color, second: Color, first_pct: u32, second_pct: u32) -> Color {
    assert_eq!(
        first_pct + second_pct,
        100,
        "a blend's weights must add up to 100"
    );
    let channel = |shift: u32| {
        let value = |color: Color| (color.rgb() >> shift) & 0xff;
        (value(first) * first_pct + value(second) * second_pct) / 100
    };
    Color::new(channel(16) << 16 | channel(8) << 8 | channel(0))
}
