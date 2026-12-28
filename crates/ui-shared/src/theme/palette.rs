#![expect(
    clippy::disallowed_methods,
    reason = "shared theme converts palette hex colors into GPUI colors"
)]
use gpui::{Hsla, rgb};
use kg_domain::{Color, Palette, TerminalColors};

#[must_use]
pub fn token_color(color: Color) -> Hsla {
    rgb(color.rgb()).into()
}

pub const FJORD_DARK: TerminalColors = TerminalColors {
    bg: Color::new(0x1a_1d24),
    fg: Color::new(0xe5_e9f0),
    cursor: Color::new(0xe5_e9f0),
    black: Color::new(0x3b_4252),
    red: Color::new(0xec_959c),
    green: Color::new(0xa8_c98e),
    yellow: Color::new(0xeb_c874),
    blue: Color::new(0x7f_a6e8),
    magenta: Color::new(0xd0_9ad6),
    cyan: Color::new(0x8f_c7d6),
    white: Color::new(0xd8_dee9),
    bright_black: Color::new(0x98_a0b0),
    bright_red: Color::new(0xf4_aab0),
    bright_green: Color::new(0xbc_d8a6),
    bright_yellow: Color::new(0xf2_d898),
    bright_blue: Color::new(0xa3_bff0),
    bright_magenta: Color::new(0xe0_b6e4),
    bright_cyan: Color::new(0xa8_d6e2),
    bright_white: Color::new(0xec_eff4),
};

pub const FJORD_LIGHT: TerminalColors = TerminalColors {
    bg: Color::new(0xee_f1f5),
    fg: Color::new(0x26_2b36),
    cursor: Color::new(0x26_2b36),
    black: Color::new(0x25_2a33),
    red: Color::new(0xa6_2f3c),
    green: Color::new(0x3c_6a2c),
    yellow: Color::new(0x80_570a),
    blue: Color::new(0x28_5f73),
    magenta: Color::new(0x6f_3a7a),
    cyan: Color::new(0x1d_6675),
    white: Color::new(0x61_6875),
    bright_black: Color::new(0x53_5c6c),
    bright_red: Color::new(0x8c_1f2c),
    bright_green: Color::new(0x2f_5b22),
    bright_yellow: Color::new(0x6b_4708),
    bright_blue: Color::new(0x1c_4c5e),
    bright_magenta: Color::new(0x5d_2a66),
    bright_cyan: Color::new(0x12_5760),
    bright_white: Color::new(0x4b_525d),
};

/// A dark neutral palette used before the shell installs its live theme source.
#[must_use]
pub fn fallback() -> Palette {
    Palette {
        bg: Color::new(0x22_262f),
        sky: Some(Color::new(0x1a_1d24)),
        surface: Color::new(0x1c_1f27),
        raised: Color::new(0x2f_3440),
        ink: Color::new(0xe5_e9f0),
        muted: Color::new(0xa7_afbf),
        line: Color::new(0x35_3b48),
        accent: Color::new(0xf0_905f),
        primary_foreground: Color::new(0x22_262f),
        action: Some(Color::new(0xf0_905f)),
        working: Color::new(0x8f_c7d6),
        needs: Color::new(0xeb_c874),
        failed: Color::new(0xec_959c),
        idle: Color::new(0xa7_afbf),
        hover: Some(Color::new(0x27_2c36)),
        added: Some(Color::new(0xa8_c98e)),
        selection: None,
        input: None,
        terminal: Some(FJORD_DARK),
    }
}
