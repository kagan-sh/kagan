use gpui::{App, Hsla};
use kg_core::Color;

use super::ThemeState;
use crate::theme::palette::token_color;

pub(crate) mod fixed {
    pub(crate) const HAIRLINE: f32 = 1.;
    pub(crate) const GAP_TIGHT: f32 = 2.;
    pub(crate) const GAP_ICON: f32 = 6.;
    pub(crate) const CHILD_INDENT: f32 = 24.;
    pub(crate) const BAR_HEIGHT: f32 = 36.;
    pub(crate) const KEY_ROW: f32 = 36.;
    pub(crate) const TRAFFIC_LIGHT_INSET: f32 = 80.;
    pub(crate) const PAGE_INSET: f32 = 8.;
    pub(crate) const HEADER_HEIGHT: f32 = 36.;
    pub(crate) const HEADER_PROJECT: f32 = 240.;

    pub(crate) const ROW_TITLE_FLOOR: f32 = 160.;
    pub(crate) const MOVE_NAME: f32 = 400.;
    pub(crate) const MOVE_HEADING_CHARS: usize = 28;
    pub(crate) const CORNER_STEP: f32 = 0.5;
    pub(crate) const SCROLL_GUTTER: f32 = 6.;
    pub(crate) const SCROLL_THUMB: f32 = 2.;
    pub(crate) const SCROLL_EDGE: f32 = 1.;
    pub(crate) const LIST_OVERSCAN: usize = 3;
    pub(crate) const SCROLL_THUMB_HOVER: f32 = 3.;
    pub(crate) const BAR_DOOR: f32 = 24.;
    pub(crate) const BAR_GATE: f32 = 32.;
    pub(crate) const FORM_CONTROL_HEIGHT: f32 = 32.;
    pub(crate) const SHELF_MAX: f32 = 320.;
    pub(crate) const SHELF_ROWS: f32 = 8.;
    pub(crate) const BRANCH_MENU: f32 = 340.;
    pub(crate) const ICON_SLOT: f32 = 24.;
    pub(crate) const MARK_SLOT: f32 = 16.;
    pub(crate) const PILL: f32 = 20.;
    pub(crate) const RULE_HEIGHT: f32 = 16.;
    pub(crate) const KIND_COLUMN: f32 = 12.;
    pub(crate) const TILE_MIN: f32 = 140.;
    pub(crate) const NUMBER_FIELD: f32 = 48.;
    pub(crate) const EMPTY_MARK: f32 = 40.;
    pub(crate) const WELCOME_MARK: f32 = 160.;
    pub(crate) const FORM_MARK: f32 = 84.;
    pub(crate) const PROGRAM_SEAL: f32 = 48.;
    pub(crate) const PROGRAM_MARK: f32 = 20.;
    pub(crate) const PROGRAM_CELL: f32 = 84.;
    pub(crate) const PROGRAM_CELL_HEIGHT: f32 = 72.;
    pub(crate) const PROGRAM_MENU: f32 = 300.;
    pub(crate) const PROGRAM_ROW_SEAL: f32 = 16.;
    pub(crate) const PROGRAM_ROW_MARK: f32 = 12.;
    pub(crate) const PROGRAM_DETAIL: f32 = 120.;
    pub(crate) const PROGRAM_ACTION: f32 = 24.;
    pub(crate) const MARK_FADE: f32 = 0.58;
    pub(crate) const EMPTY_LINE: f32 = 360.;
    #[cfg(feature = "desktop")]
    pub(crate) const PROTOTYPE_HEIGHT: f32 = 360.;
    #[cfg(feature = "desktop")]
    pub(crate) const PROTOTYPE_BYTES: usize = 64 * 1024;
    #[cfg(feature = "desktop")]
    pub(crate) const PROTOTYPE_WARM: usize = 3;
    pub(crate) const MENU_LABEL: f32 = 476.;
    pub(crate) const QUESTION_BODY: f32 = 320.;
    pub(crate) const CHOICE_RADIO: f32 = 14.;
    pub(crate) const CHOICE_DOT: f32 = 6.;
    pub(crate) const ABOUT_WIDTH: f32 = 360.;
    pub(crate) const ABOUT_HEIGHT: f32 = 368.;
    pub(crate) const ABOUT_ICON: f32 = 96.;
    pub(crate) const ABOUT_PAD: f32 = 24.;
}

pub(crate) const FOCUS_WIDTH: f32 = 2.;

pub(crate) const SCRIM_ALPHA: f32 = 0.6;

pub(crate) fn disabled_ink(cx: &App) -> Hsla {
    let state = ThemeState::global(cx);
    let palette = &state.read(cx).palette;
    token_color(blend(palette.muted, palette.bg, 60, 40))
}

pub(crate) fn scrim(cx: &App) -> Hsla {
    token_color(ThemeState::global(cx).read(cx).palette.bg).alpha(SCRIM_ALPHA)
}

fn blend(first: Color, second: Color, first_pct: u32, second_pct: u32) -> Color {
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

#[cfg(test)]
mod tests {
    use super::{SCRIM_ALPHA, blend};
    use kg_core::Color;

    #[test]
    fn scrim_alpha_matches_its_hex_byte() {
        let byte = f32::from(0x99u8) / 255.;
        assert!((byte - SCRIM_ALPHA).abs() < 0.005);
    }

    #[test]
    fn a_blend_keeps_the_endpoints_and_the_middle() {
        let black = Color::new(0);
        let white = Color::new(0xff_ffff);
        assert_eq!(blend(black, white, 100, 0), black);
        assert_eq!(blend(black, white, 0, 100), white);
        assert_eq!(blend(black, white, 50, 50), Color::new(0x7f_7f7f));
    }
}
