use gpui::{App, Hsla};
use kg_domain::Color;

use super::ThemeState;
use crate::theme::palette::token_color;

/// The sizes look.md keeps off the six-step space scale, so a view spells none of them as a number.
pub(crate) mod fixed {
    /// A hairline: one drawn point, never a scaled spacing step.
    pub(crate) const HAIRLINE: f32 = 1.;
    /// A settings title to its note, and the inset inside a segmented control.
    pub(crate) const GAP_TIGHT: f32 = 2.;
    /// Between rail icons, and in the title bar's thread heading.
    pub(crate) const GAP_ICON: f32 = 6.;
    /// One item in a scope segment.
    pub(crate) const SEGMENT_ITEM: f32 = 20.;
    /// One child thread's indent.
    pub(crate) const CHILD_INDENT: f32 = 24.;
    /// A tab bar or the terminal strip.
    pub(crate) const BAR_HEIGHT: f32 = 36.;
    /// One row of the keyboard's list of keys.
    pub(crate) const KEY_ROW: f32 = 36.;
    /// The left inset the macOS traffic lights need.
    pub(crate) const TRAFFIC_LIGHT_INSET: f32 = 80.;
    /// The sky around the lifted page's top, right and bottom edges, and between it and the list.
    pub(crate) const PAGE_INSET: f32 = 8.;
    /// The lifted page's header row.
    pub(crate) const HEADER_HEIGHT: f32 = 36.;
    /// The most room the header's project name takes, so a long one never eats the thread title.
    pub(crate) const HEADER_PROJECT: f32 = 240.;

    /// The room an archived row's title keeps before its project caption gives way.
    pub(crate) const ROW_TITLE_FLOOR: f32 = 160.;
    /// The most a project's name takes in a move row: under the thread menu's widest row, so a
    /// long name is cut at its own ellipsis rather than at the menu's edge.
    pub(crate) const MOVE_NAME: f32 = 400.;
    /// The most characters a move card's heading keeps of a thread title before its ellipsis, so
    /// the words it keeps fit the card; the full title stays in the tooltip.
    pub(crate) const MOVE_HEADING_CHARS: usize = 28;
    /// One slice of a page corner's mask.
    pub(crate) const CORNER_STEP: f32 = 0.5;
    /// The thread list's right gutter, so its rows end clear of the scroll thumb.
    pub(crate) const SCROLL_GUTTER: f32 = 6.;
    /// The thread list's scroll thumb, a hairline at rest.
    pub(crate) const SCROLL_THUMB: f32 = 2.;
    /// The slack a scroll offset gets at its far edge: within it, a list counts as scrolled to
    /// that edge, so rounding never draws a cut edge that is not there.
    pub(crate) const SCROLL_EDGE: f32 = 1.;
    /// The rows a frame of the thread list draws past its window, each side, so a nudge of the
    /// wheel never shows a gap before the next frame fills it.
    pub(crate) const LIST_OVERSCAN: usize = 3;
    /// The thumb while the pointer is on it or it is dragged.
    pub(crate) const SCROLL_THUMB_HOVER: f32 = 3.;
    /// The meridian's hairline, measured from the transcript's right edge. The kit's thumb keeps
    /// the 12 nearest the edge, so the line and its ticks stay clear of it.
    pub(crate) const MERIDIAN_INSET: f32 = 24.;
    /// The band the pointer aims at, left of the line and 8 points clear of the thumb.
    pub(crate) const MERIDIAN_AIM: f32 = 20.;
    pub(crate) const MERIDIAN_ANCHOR_STEP: f32 = 2.;
    pub(crate) const MERIDIAN_BAND: f32 = 24.;
    /// One tick: the diamond's side, and the distance below which two ticks merge.
    pub(crate) const MERIDIAN_TICK: f32 = 6.;
    pub(crate) const MERIDIAN_GAP: f32 = 8.;
    /// The in-view bar across the line.
    pub(crate) const MERIDIAN_BAR: f32 = 8.;
    /// The ledger's card: its width and the height past which its list scrolls.
    pub(crate) const LEDGER_WIDTH: f32 = 288.;
    pub(crate) const LEDGER_MAX: f32 = 360.;
    /// The panels door and the `+N` gate at the end of a tab bar.
    pub(crate) const BAR_DOOR: f32 = 24.;
    pub(crate) const BAR_GATE: f32 = 32.;
    /// A field or a button in a form.
    pub(crate) const FORM_CONTROL_HEIGHT: f32 = 32.;
    /// The shelf's widest card, at a wide list.
    pub(crate) const SHELF_MAX: f32 = 320.;
    /// The shelf's whole rows before it scrolls.
    pub(crate) const SHELF_ROWS: f32 = 8.;
    /// The branch picker's own card, opened under its control.
    pub(crate) const BRANCH_MENU: f32 = 340.;
    /// One 24-point control's slot at a row's end, such as its `…`.
    pub(crate) const ICON_SLOT: f32 = 24.;
    /// One state mark's slot in a row.
    pub(crate) const MARK_SLOT: f32 = 16.;
    pub(crate) const PILL: f32 = 20.;
    pub(crate) const TOOL: f32 = 16.;
    pub(crate) const RULE_HEIGHT: f32 = 16.;
    pub(crate) const KIND_COLUMN: f32 = 12.;
    /// The narrowest a theme tile may be before the grid wraps: four fit the settings row.
    pub(crate) const TILE_MIN: f32 = 140.;
    /// A settings row's number field, such as the days an archived thread is kept.
    pub(crate) const NUMBER_FIELD: f32 = 48.;
    /// An empty column's mark.
    pub(crate) const EMPTY_MARK: f32 = 40.;
    /// The welcome mark: the kg outline filled with engraved rings.
    pub(crate) const WELCOME_MARK: f32 = 160.;
    /// The start form's mark: the same ringed mark, smaller.
    pub(crate) const FORM_MARK: f32 = 84.;
    /// A program's seal in the new-thread form: the circle, the mark inside it, and its cell.
    pub(crate) const PROGRAM_SEAL: f32 = 48.;
    pub(crate) const PROGRAM_MARK: f32 = 20.;
    pub(crate) const PROGRAM_CELL: f32 = 84.;
    pub(crate) const PROGRAM_CELL_HEIGHT: f32 = 72.;
    /// The searchable card the opener shows, and a row's circle, mark and trailing detail.
    pub(crate) const PROGRAM_MENU: f32 = 300.;
    pub(crate) const PROGRAM_ROW_SEAL: f32 = 16.;
    pub(crate) const PROGRAM_ROW_MARK: f32 = 12.;
    pub(crate) const PROGRAM_DETAIL: f32 = 120.;
    /// A saved seal's own menu: a 24-point target whose 12-point mark keeps the free corner its
    /// 48-point circle leaves in the 72-point cell.
    pub(crate) const PROGRAM_ACTION: f32 = 24.;
    /// The brand mark's fade on a moment screen: the welcome and the start form.
    pub(crate) const MARK_FADE: f32 = 0.58;
    /// An empty column's one line, at its widest.
    pub(crate) const EMPTY_LINE: f32 = 360.;
    /// A prototype's page in a message: a small page the person scrolls inside.
    pub(crate) const PROTOTYPE_HEIGHT: f32 = 360.;
    /// The most HTML one prototype fence may hold, and the number its sentence names.
    pub(crate) const PROTOTYPE_BYTES: usize = 64 * 1024;
    /// Live prototype frames held per window, oldest dropped past this.
    pub(crate) const PROTOTYPE_WARM: usize = 3;
    pub(crate) const MERMAID_MIN_HEIGHT: f32 = 120.;
    pub(crate) const MERMAID_MAX_HEIGHT: f32 = 520.;
    pub(crate) const MERMAID_WIDTH: f32 = 640.;
    pub(crate) const MERMAID_HEIGHT: f32 = 400.;
    pub(crate) const MERMAID_CACHE: usize = 128;
    /// The usage popover's width, its header row, its limit rows, and the room eight of them take.
    pub(crate) const USAGE_WIDTH: f32 = 340.;
    pub(crate) const USAGE_HEAD: f32 = 32.;
    pub(crate) const USAGE_ROW: f32 = 28.;
    pub(crate) const USAGE_ROWS: f32 = 8.;
    pub(crate) const USAGE_METER: f32 = 10.;
    /// The widest a sign-in's account is drawn before it is cut.
    pub(crate) const USAGE_ACCOUNT: f32 = 130.;
    /// The used line inside the usage meter, where it sits, and the diamond that ends it.
    pub(crate) const USAGE_LINE: f32 = 2.;
    pub(crate) const USAGE_LINE_TOP: f32 = 4.;
    pub(crate) const USAGE_DIAMOND: f32 = 6.;
    /// A limit row's label, percent and time-left columns.
    pub(crate) const USAGE_LABEL: f32 = 92.;
    pub(crate) const USAGE_PERCENT: f32 = 40.;
    pub(crate) const USAGE_LEFT: f32 = 80.;
    /// The widest label in the kit's popup menu: its 31.25rem cap less the menu's insets, because
    /// an element row does not shrink to that cap.
    pub(crate) const MENU_LABEL: f32 = 476.;
    /// The cap a question's body scrolls at, its radio mark and dot.
    pub(crate) const QUESTION_BODY: f32 = 320.;
    pub(crate) const CHOICE_RADIO: f32 = 14.;
    pub(crate) const CHOICE_DOT: f32 = 6.;
    /// About's own window: 360 wide and 368 tall for its first frame, before the painted rows set
    /// both sides; the app icon is 96, and 24 sits under the footer and on each side of the card.
    pub(crate) const ABOUT_WIDTH: f32 = 360.;
    pub(crate) const ABOUT_HEIGHT: f32 = 368.;
    pub(crate) const ABOUT_ICON: f32 = 96.;
    pub(crate) const ABOUT_PAD: f32 = 24.;
}

/// The ring a focused control draws, in pixels.
pub(crate) const FOCUS_WIDTH: f32 = 2.;

pub(crate) const SCRIM_ALPHA: f32 = 0.6;
pub(crate) const SCRIM_ALPHA_BYTE: u8 = 0x99;

/// The text of a disabled control: dimmer than `muted`, so it reads as a label and not as live.
pub(crate) fn disabled_ink(cx: &App) -> Hsla {
    let state = ThemeState::global(cx);
    let palette = &state.read(cx).palette;
    token_color(blend(palette.muted, palette.bg, 60, 40))
}

/// The wash a sheet lays over the window: the window's own ground, partly transparent.
pub(crate) fn scrim(cx: &App) -> Hsla {
    token_color(ThemeState::global(cx).read(cx).palette.bg).alpha(SCRIM_ALPHA)
}

// `first` at `first_pct` and `second` at `second_pct`, channel by channel. Both callers pass 60
// and 40, so a weight edit that stops adding up to 100 is caught rather than skewing a token.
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
    use super::{SCRIM_ALPHA, SCRIM_ALPHA_BYTE, blend};
    use kg_domain::Color;

    #[test]
    fn scrim_alpha_matches_its_hex_byte() {
        let byte = f32::from(SCRIM_ALPHA_BYTE) / 255.;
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
