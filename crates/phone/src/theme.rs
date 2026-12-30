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
            Self::Fjord => "Ember Fjord",
            Self::Ember => "Ember",
            Self::Grey => "Neutral grey",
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
    #[default]
    Dark,
    Light,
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

fn build_kit_theme(id: PhoneThemeId, mode: ThemeMode) -> Theme {
    let mut theme = kg_ui_shared::theme::colors::kit_theme(&id.palette(mode), mode);
    theme.font_family = SharedString::from("Inter");
    theme.mono_font_family = SharedString::from("JetBrains Mono");
    theme.font_size = px(15.0);
    theme.mono_font_size = px(13.0);
    theme
}

impl ThemeSource for PhoneThemeSource {
    fn palette(&self, _cx: &App) -> Palette {
        let (id, mode) = self.state.get();
        id.palette(mode)
    }

    fn look(&self, _cx: &App) -> Look {
        Look::default()
    }

    fn mode(&self, _cx: &App) -> ThemeMode {
        self.state.get().1
    }

    fn icon_fonts(&self, _cx: &App) -> Option<FontFallbacks> {
        None
    }
}

struct ThemeSwatch {
    bg: u32,
    sky: u32,
    surface: u32,
    raised: u32,
    hover: u32,
    ink: u32,
    muted: u32,
    line: u32,
    accent: u32,
    working: u32,
    needs: u32,
    failed: u32,
    added: u32,
    dark: bool,
}

impl ThemeSwatch {
    fn into_palette(self) -> Palette {
        Palette {
            bg: Color::new(self.bg),
            sky: Some(Color::new(self.sky)),
            surface: Color::new(self.surface),
            raised: Color::new(self.raised),
            ink: Color::new(self.ink),
            muted: Color::new(self.muted),
            line: Color::new(self.line),
            accent: Color::new(self.accent),
            primary_foreground: Color::new(self.bg),
            action: Some(Color::new(self.accent)),
            working: Color::new(self.working),
            needs: Color::new(self.needs),
            failed: Color::new(self.failed),
            idle: Color::new(self.muted),
            hover: Some(Color::new(self.hover)),
            added: Some(Color::new(self.added)),
            selection: None,
            input: None,
            terminal: Some(if self.dark { FJORD_DARK } else { FJORD_LIGHT }),
        }
    }
}

fn night_dark() -> Palette {
    ThemeSwatch {
        bg: 0x12_1a28,
        sky: 0x0b_111c,
        surface: 0x0d_141f,
        raised: 0x1e_2839,
        hover: 0x17_202e,
        ink: 0xec_e9e1,
        muted: 0xa3_adb5,
        line: 0x2b_3647,
        accent: 0xe0_7a4c,
        working: 0x8f_c7d6,
        needs: 0xec_c46e,
        failed: 0xec_959c,
        added: 0xa8_c98e,
        dark: true,
    }
    .into_palette()
}

fn night_light() -> Palette {
    ThemeSwatch {
        bg: 0xf4_f1e8,
        sky: 0xeb_e7db,
        surface: 0xeb_e7dc,
        raised: 0xe0_dbcf,
        hover: 0xe6_e2d7,
        ink: 0x19_1d23,
        muted: 0x59_616b,
        line: 0x7d_7669,
        accent: 0xa1_400c,
        working: 0x28_5f73,
        needs: 0x7c_5a10,
        failed: 0xa6_2f3c,
        added: 0x3c_6a2c,
        dark: false,
    }
    .into_palette()
}

fn fjord_dark() -> Palette {
    ThemeSwatch {
        bg: 0x22_262f,
        sky: 0x1a_1d24,
        surface: 0x1c_1f27,
        raised: 0x2f_3440,
        hover: 0x27_2c36,
        ink: 0xe5_e9f0,
        muted: 0xa7_afbf,
        line: 0x35_3b48,
        accent: 0xf0_905f,
        working: 0x8f_c7d6,
        needs: 0xeb_c874,
        failed: 0xec_959c,
        added: 0xa8_c98e,
        dark: true,
    }
    .into_palette()
}

fn fjord_light() -> Palette {
    ThemeSwatch {
        bg: 0xee_f1f5,
        sky: 0xe7_ebf1,
        surface: 0xe4_e8ee,
        raised: 0xd8_dee7,
        hover: 0xdd_e3eb,
        ink: 0x26_2b36,
        muted: 0x53_5c6c,
        line: 0xd3_d9e2,
        accent: 0x9a_4116,
        working: 0x28_5f73,
        needs: 0x80_570a,
        failed: 0xa6_2f3c,
        added: 0x3c_6a2c,
        dark: false,
    }
    .into_palette()
}

fn ember_dark() -> Palette {
    ThemeSwatch {
        bg: 0x17_1614,
        sky: 0x0f_0e0d,
        surface: 0x12_1110,
        raised: 0x24_221f,
        hover: 0x1c_1b18,
        ink: 0xec_e8e0,
        muted: 0x95_8f84,
        line: 0x2a_2825,
        accent: 0xff_8a4c,
        working: 0xec_e8e0,
        needs: 0xff_8a4c,
        failed: 0xff_9aa6,
        added: 0x8b_c58e,
        dark: true,
    }
    .into_palette()
}

fn ember_light() -> Palette {
    ThemeSwatch {
        bg: 0xfb_faf7,
        sky: 0xf2_f0e9,
        surface: 0xf4_f2ed,
        raised: 0xe9_e5dd,
        hover: 0xef_ece6,
        ink: 0x1c_1a17,
        muted: 0x6a_645a,
        line: 0xe6_e1d7,
        accent: 0xb8_3a06,
        working: 0x1c_1a17,
        needs: 0xb8_3a06,
        failed: 0xb4_233a,
        added: 0x2f_6d33,
        dark: false,
    }
    .into_palette()
}

fn grey_dark() -> Palette {
    ThemeSwatch {
        bg: 0x1e_1f24,
        sky: 0x16_171a,
        surface: 0x19_1a1e,
        raised: 0x2b_2c32,
        hover: 0x25_262c,
        ink: 0xe4_e5e9,
        muted: 0x9b_9da7,
        line: 0x33_343b,
        accent: 0x8f_a8ff,
        working: 0x8f_a8ff,
        needs: 0xe3_c878,
        failed: 0xff_9aa6,
        added: 0x5f_bf7a,
        dark: true,
    }
    .into_palette()
}

fn grey_light() -> Palette {
    ThemeSwatch {
        bg: 0xff_ffff,
        sky: 0xf3_f3f5,
        surface: 0xf6_f6f7,
        raised: 0xec_ecee,
        hover: 0xf0_f0f2,
        ink: 0x1d_1e23,
        muted: 0x62_646e,
        line: 0xe2_e2e6,
        accent: 0x3a_55c8,
        working: 0x3a_55c8,
        needs: 0x7a_5600,
        failed: 0xb4_233a,
        added: 0x1f_7a3d,
        dark: false,
    }
    .into_palette()
}
