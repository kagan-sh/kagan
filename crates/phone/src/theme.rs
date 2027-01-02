use std::cell::Cell;
use std::rc::Rc;

use gpui::{App, FontFallbacks, SharedString, px};
use kg_domain::{Color, Look, Palette};
use kg_kit::component::{Theme, ThemeMode};
use kg_ui_shared::theme::ThemeSource;
use kg_ui_shared::theme::palette::{FJORD_DARK, FJORD_LIGHT};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PhoneThemeId {
    #[default]
    Night,
    Fjord,
    Ember,
    Grey,
}

impl PhoneThemeId {
    pub const ALL: [Self; 4] = [Self::Night, Self::Fjord, Self::Ember, Self::Grey];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Night => "Night Engraving",
            Self::Fjord => "Fjord",
            Self::Ember => "Ember",
            Self::Grey => "Neutral grey",
        }
    }

    #[must_use]
    pub const fn short(self) -> &'static str {
        match self {
            Self::Night => "Night",
            Self::Fjord => "Fjord",
            Self::Ember => "Ember",
            Self::Grey => "Grey",
        }
    }

    #[must_use]
    pub fn palette(self, mode: ThemeMode) -> Palette {
        match (self, mode) {
            (Self::Night, ThemeMode::Dark) => night_dark(),
            (Self::Night, ThemeMode::Light) => night_light(),
            (Self::Fjord, ThemeMode::Dark) => fjord_dark(),
            (Self::Fjord, ThemeMode::Light) => fjord_light(),
            (Self::Ember, ThemeMode::Dark) => ember_dark(),
            (Self::Ember, ThemeMode::Light) => ember_light(),
            (Self::Grey, ThemeMode::Dark) => grey_dark(),
            (Self::Grey, ThemeMode::Light) => grey_light(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemeChoice {
    Dark,
    Light,
    #[default]
    System,
}

impl ThemeChoice {
    #[must_use]
    pub const fn resolve(self, system: ThemeMode) -> ThemeMode {
        match self {
            Self::Dark => ThemeMode::Dark,
            Self::Light => ThemeMode::Light,
            Self::System => system,
        }
    }
}

#[derive(Clone, Debug)]
pub struct PhoneThemeSource {
    state: Rc<Cell<(PhoneThemeId, ThemeMode)>>,
}

impl PhoneThemeSource {
    #[must_use]
    pub fn new(id: PhoneThemeId, mode: ThemeMode) -> Self {
        Self {
            state: Rc::new(Cell::new((id, mode))),
        }
    }

    pub fn set(&self, id: PhoneThemeId, mode: ThemeMode) {
        self.state.set((id, mode));
    }

    #[must_use]
    pub fn current(&self) -> (PhoneThemeId, ThemeMode) {
        self.state.get()
    }

    pub fn install(&self, cx: &mut App) {
        kg_ui_shared::theme::install(cx, Rc::new(self.clone()));
        let (id, mode) = self.state.get();
        Theme::install(cx, build_kit_theme(id, mode));
    }

    pub fn apply(&self, id: PhoneThemeId, mode: ThemeMode, cx: &mut App) {
        self.state.set((id, mode));
        Theme::install(cx, build_kit_theme(id, mode));
        cx.refresh_windows();
    }
}

pub(crate) fn mobile_look() -> Look {
    let mut look = Look::default();
    look.radius.radius = 12;
    look.type_sizes.caption = 13;
    look.type_sizes.body = 15;
    look.type_sizes.title = 18;
    look.type_sizes.display = 28;
    look.type_sizes.mono = 13;
    look.row = 56;
    look.control = 44;
    look
}

fn build_kit_theme(id: PhoneThemeId, mode: ThemeMode) -> Theme {
    let palette = id.palette(mode);
    let mut theme = kg_ui_shared::theme::colors::kit_theme(&palette, mode);
    let look = mobile_look();
    theme.font_family = SharedString::from("Inter");
    theme.mono_font_family = SharedString::from("JetBrains Mono");
    theme.font_size = px(f32::from(look.type_sizes.body));
    theme.mono_font_size = px(f32::from(look.type_sizes.mono));
    theme.radius = px(f32::from(look.radius.radius));
    theme.radius_lg = px(16.0);
    theme.input = kg_ui_shared::theme::token_color(palette.line);
    theme
}

/// Returns `(background, foreground, border)` colors for a disabled Send button with >=4.5:1 contrast.
#[must_use]
pub fn disabled_send_colors(palette: &Palette) -> (Color, Color, Color) {
    (palette.raised, palette.muted, palette.line)
}

/// Returns `(fill, ink)` colors for destructive swipe action buttons (refined crimson + white ink).
#[must_use]
pub fn swipe_destructive_colors(mode: ThemeMode) -> (Color, Color) {
    let fill = match mode {
        ThemeMode::Dark => Color::new(0xc8_2333),
        ThemeMode::Light => Color::new(0xc4_2030),
    };
    (fill, Color::new(0xff_ffff))
}

impl ThemeSource for PhoneThemeSource {
    fn palette(&self, _cx: &App) -> Palette {
        let (id, mode) = self.state.get();
        id.palette(mode)
    }

    fn look(&self, _cx: &App) -> Look {
        mobile_look()
    }

    fn mode(&self, _cx: &App) -> ThemeMode {
        self.state.get().1
    }

    fn icon_fonts(&self, _cx: &App) -> Option<FontFallbacks> {
        None
    }
}

fn swatch(base: [u32; 5], text: [u32; 4], states: [u32; 4], dark: bool) -> Palette {
    let [bg, sky, surface, raised, hover] = base;
    let [ink, muted, line, accent] = text;
    let [working, needs, failed, added] = states;
    Palette {
        bg: Color::new(bg),
        sky: Some(Color::new(sky)),
        surface: Color::new(surface),
        raised: Color::new(raised),
        ink: Color::new(ink),
        muted: Color::new(muted),
        line: Color::new(line),
        accent: Color::new(accent),
        primary_foreground: Color::new(bg),
        action: Some(Color::new(accent)),
        working: Color::new(working),
        needs: Color::new(needs),
        failed: Color::new(failed),
        idle: Color::new(muted),
        hover: Some(Color::new(hover)),
        added: Some(Color::new(added)),
        selection: None,
        input: None,
        terminal: Some(if dark { FJORD_DARK } else { FJORD_LIGHT }),
    }
}

fn night_dark() -> Palette {
    swatch(
        [0x18_1b22, 0x12_151b, 0x1f_232c, 0x2a_2f39, 0x24_2932],
        [0xf0_ede5, 0xa5_adb8, 0x46_4d5c, 0xe0_7a4c],
        [0x8f_c7d6, 0xec_c46e, 0xec_959c, 0xa8_c98e],
        true,
    )
}

fn night_light() -> Palette {
    swatch(
        [0xf4_f1e8, 0xeb_e7db, 0xeb_e7dc, 0xe0_dbcf, 0xe6_e2d7],
        [0x19_1d23, 0x59_616b, 0x7d_7669, 0xa1_400c],
        [0x28_5f73, 0x7c_5a10, 0xa6_2f3c, 0x3c_6a2c],
        false,
    )
}

fn fjord_dark() -> Palette {
    swatch(
        [0x22_262f, 0x1a_1d24, 0x1c_1f27, 0x2f_3440, 0x27_2c36],
        [0xe5_e9f0, 0xa7_afbf, 0x4c_5466, 0xf0_905f],
        [0x8f_c7d6, 0xeb_c874, 0xec_959c, 0xa8_c98e],
        true,
    )
}

fn fjord_light() -> Palette {
    swatch(
        [0xee_f1f5, 0xe7_ebf1, 0xe4_e8ee, 0xd8_dee7, 0xdd_e3eb],
        [0x26_2b36, 0x53_5c6c, 0xd3_d9e2, 0x9a_4116],
        [0x28_5f73, 0x80_570a, 0xa6_2f3c, 0x3c_6a2c],
        false,
    )
}

fn ember_dark() -> Palette {
    swatch(
        [0x17_1614, 0x0f_0e0d, 0x12_1110, 0x24_221f, 0x1c_1b18],
        [0xec_e8e0, 0x95_8f84, 0x45_413c, 0xff_8a4c],
        [0xec_e8e0, 0xff_8a4c, 0xff_9aa6, 0x8b_c58e],
        true,
    )
}

fn ember_light() -> Palette {
    swatch(
        [0xfb_faf7, 0xf2_f0e9, 0xf4_f2ed, 0xe9_e5dd, 0xef_ece6],
        [0x1c_1a17, 0x6a_645a, 0xe6_e1d7, 0xb8_3a06],
        [0x1c_1a17, 0xb8_3a06, 0xb4_233a, 0x2f_6d33],
        false,
    )
}

fn grey_dark() -> Palette {
    swatch(
        [0x1e_1f24, 0x16_171a, 0x19_1a1e, 0x2b_2c32, 0x25_262c],
        [0xe4_e5e9, 0x9b_9da7, 0x4a_4c56, 0x8f_a8ff],
        [0x8f_a8ff, 0xe3_c878, 0xff_9aa6, 0x5f_bf7a],
        true,
    )
}

fn grey_light() -> Palette {
    swatch(
        [0xff_ffff, 0xf3_f3f5, 0xf6_f6f7, 0xec_ecee, 0xf0_f0f2],
        [0x1d_1e23, 0x62_646e, 0xe2_e2e6, 0x3a_55c8],
        [0x3a_55c8, 0x7a_5600, 0xb4_233a, 0x1f_7a3d],
        false,
    )
}
