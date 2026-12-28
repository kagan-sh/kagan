use gpui::{
    App, Global, Hsla, IsZero as _, Pixels, SharedString, Styled as _, WindowAppearance, px,
};
use serde::{Deserialize, Serialize};

use crate::base::{
    ColorTokens, RadiusTokens, ScrollbarMode, ScrollbarMotion, SemanticThemeTokens, ShadowTokens,
    SpacingTokens, TypographyTokens, input::CursorBlink,
};

pub fn init(cx: &mut App) {
    if !cx.has_global::<Theme>() {
        cx.set_global(Theme::default());
    }
}

pub trait ActiveTheme {
    fn theme(&self) -> &Theme;
}

impl ActiveTheme for App {
    #[inline(always)]
    fn theme(&self) -> &Theme {
        Theme::global(self)
    }
}

fn scrollbar_motion(mode: ScrollbarMode) -> ScrollbarMotion {
    ScrollbarMotion::default()
        .with_idle(std::time::Duration::from_secs(2))
        .with_enter(std::time::Duration::from_millis(300))
        .with_exit(std::time::Duration::from_millis(500))
        .with_expand(std::time::Duration::from_millis(300))
        .with_entrance(crate::base::ScrollbarEntrance::Fade)
        .with_thumb_hover_entrance(match mode {
            ScrollbarMode::Scrolling | ScrollbarMode::Always => {
                crate::base::ScrollbarEntrance::Fade
            }
            ScrollbarMode::Hover => crate::base::ScrollbarEntrance::SlideAndFade,
        })
}

#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct Theme {
    pub mode: ThemeMode,
    pub transparent: Hsla,
    pub overlay: Hsla,
    pub background: Hsla,
    pub foreground: Hsla,
    pub border: Hsla,
    pub muted: Hsla,
    pub muted_foreground: Hsla,
    pub accent: Hsla,
    pub accent_foreground: Hsla,
    pub action: Hsla,
    pub primary: Hsla,
    pub primary_foreground: Hsla,
    pub secondary: Hsla,
    pub secondary_foreground: Hsla,
    pub danger: Hsla,
    pub danger_foreground: Hsla,
    pub warning: Hsla,
    pub warning_foreground: Hsla,
    pub success: Hsla,
    pub info: Hsla,
    pub popover: Hsla,
    pub popover_foreground: Hsla,
    pub list_hover: Hsla,
    pub list_active: Hsla,
    pub list_highlight_foreground: Hsla,
    pub sidebar: Hsla,
    pub sidebar_foreground: Hsla,
    pub sidebar_accent: Hsla,
    pub group_box: Hsla,
    pub selection: Hsla,
    pub input: Hsla,
    pub ring: Hsla,
    pub caret: Hsla,
    pub link: Hsla,
    pub link_hover: Hsla,
    pub link_active: Hsla,
    pub scrollbar: Hsla,
    pub scrollbar_thumb: Hsla,
    pub scrollbar_thumb_hover: Hsla,
    pub tab_bar_segmented: Hsla,
    pub table: Hsla,
    pub table_head: Hsla,
    pub table_head_foreground: Hsla,
    pub table_hover: Hsla,
    pub table_row_border: Hsla,
    pub blue: Hsla,
    pub font_family: SharedString,
    pub mono_font_family: SharedString,
    pub font_size: Pixels,
    pub mono_font_size: Pixels,
    pub radius: Pixels,
    pub radius_lg: Pixels,
    pub shadow: bool,
    pub focus_ring: bool,
    pub scrollbar_mode: ScrollbarMode,
    pub cursor_blink: CursorBlink,
}

impl Default for Theme {
    fn default() -> Self {
        let black = Hsla::transparent_black();
        Self {
            mode: ThemeMode::Light,
            transparent: black,
            overlay: black,
            background: Hsla::white(),
            foreground: Hsla::black(),
            border: black,
            muted: black,
            muted_foreground: black,
            accent: black,
            accent_foreground: black,
            action: black,
            primary: black,
            primary_foreground: black,
            secondary: black,
            secondary_foreground: black,
            danger: black,
            danger_foreground: black,
            warning: black,
            warning_foreground: black,
            success: black,
            info: black,
            popover: black,
            popover_foreground: black,
            list_hover: black,
            list_active: black,
            list_highlight_foreground: black,
            sidebar: black,
            sidebar_foreground: black,
            sidebar_accent: black,
            group_box: black,
            selection: black,
            input: black,
            ring: black,
            caret: black,
            link: black,
            link_hover: black,
            link_active: black,
            scrollbar: black,
            scrollbar_thumb: black,
            scrollbar_thumb_hover: black,
            tab_bar_segmented: black,
            table: black,
            table_head: black,
            table_head_foreground: black,
            table_hover: black,
            table_row_border: black,
            blue: black,
            font_family: ".SystemUIFont".into(),
            mono_font_family: "Menlo".into(),
            font_size: px(16.),
            mono_font_size: px(13.),
            radius: px(6.),
            radius_lg: px(8.),
            shadow: true,
            focus_ring: true,
            scrollbar_mode: ScrollbarMode::default(),
            cursor_blink: CursorBlink::default(),
        }
    }
}

impl Global for Theme {}

impl Theme {
    #[inline(always)]
    pub fn global(cx: &App) -> &Theme {
        cx.global::<Theme>()
    }

    #[inline(always)]
    pub fn global_mut(cx: &mut App) -> &mut Theme {
        cx.global_mut::<Theme>()
    }

    pub fn install(cx: &mut App, theme: Theme) {
        let base = theme.base_theme();
        let style = base_text_view_style(&theme);
        let dark = theme.is_dark();
        cx.set_global(theme);
        cx.set_global(base);
        install_text_view_defaults(style, dark, cx);
        cx.refresh_windows();
    }

    #[inline(always)]
    pub fn is_dark(&self) -> bool {
        self.mode.is_dark()
    }

    pub fn input_background(&self) -> Hsla {
        if self.is_dark() {
            self.input.opacity(0.3)
        } else {
            self.background
        }
    }

    pub fn radius_full(&self) -> Pixels {
        if self.radius.is_zero() {
            px(0.)
        } else {
            px(9999.)
        }
    }

    fn radius_tokens(&self) -> RadiusTokens {
        let mut radius = RadiusTokens::default();
        radius.none = px(0.);
        radius.sm = self.radius / 2.;
        radius.md = self.radius;
        radius.lg = self.radius_lg;
        radius.xl = self.radius * 2.;
        radius.full = self.radius_full();
        radius
    }

    fn typography_tokens(&self) -> TypographyTokens {
        let mut tokens = TypographyTokens::default();
        tokens.sans = self.font_family.clone();
        tokens.mono = self.mono_font_family.clone();
        tokens.md.size = self.font_size;
        tokens.mono_md.size = self.mono_font_size;
        tokens
    }

    fn semantic_tokens(&self) -> SemanticThemeTokens {
        let mut tokens = SemanticThemeTokens::default();
        tokens.colors = ColorTokens {
            background: self.background,
            foreground: self.foreground,
            surface: self.popover,
            surface_foreground: self.popover_foreground,
            primary: self.primary,
            primary_foreground: self.primary_foreground,
            secondary: self.secondary,
            secondary_foreground: self.secondary_foreground,
            muted: self.muted,
            muted_foreground: self.muted_foreground,
            accent: self.accent,
            accent_foreground: self.accent_foreground,
            destructive: self.danger,
            destructive_foreground: self.danger_foreground,
            border: self.border,
            input: self.input,
            ring: self.ring,
            selection: self.selection,
        };
        tokens.radius = self.radius_tokens();
        tokens.spacing = SpacingTokens::default();
        tokens.typography = self.typography_tokens();
        tokens.shadow = if self.shadow {
            ShadowTokens::elevations(self.transparent.alpha(0.18))
        } else {
            ShadowTokens::default()
        };
        tokens
    }

    fn base_theme(&self) -> crate::base::Theme {
        let mut theme = crate::base::Theme::default();
        theme.appearance = if self.is_dark() {
            crate::base::ThemeAppearance::Dark
        } else {
            crate::base::ThemeAppearance::Light
        };
        theme.tokens = self.semantic_tokens();
        theme.scrollbar = crate::base::ScrollbarTheme::new()
            .with_mode(self.scrollbar_mode)
            .with_motion(scrollbar_motion(self.scrollbar_mode))
            .with_styles(
                crate::base::ScrollbarStyles::default()
                    .track(|style| style.bg(self.scrollbar))
                    .track_hover(|style| style.bg(self.scrollbar))
                    .track_active(|style| style.bg(self.scrollbar).border_color(self.border))
                    .thumb(|style| style.bg(self.scrollbar_thumb).radius(self.radius))
                    .thumb_hover(|style| style.bg(self.scrollbar_thumb_hover).radius(self.radius))
                    .thumb_active(|style| style.bg(self.scrollbar_thumb_hover).radius(self.radius)),
            );
        theme.resizable.handle = Some(self.border);
        theme.resizable.active_handle = Some(self.ring);
        theme.cursor_blink = self.cursor_blink;
        theme
    }
}

fn base_text_view_style(theme: &Theme) -> crate::base::TextViewStyle {
    let radius = theme.radius;
    let mut table = gpui::StyleRefinement::default();
    table.corner_radii.top_left = Some(radius.into());
    table.corner_radii.top_right = Some(radius.into());
    table.corner_radii.bottom_left = Some(radius.into());
    table.corner_radii.bottom_right = Some(radius.into());
    let mut code_block = gpui::StyleRefinement::default();
    code_block.corner_radii = table.corner_radii.clone();
    let table_head = gpui::StyleRefinement::default()
        .bg(theme.table_head)
        .text_color(theme.table_head_foreground);

    crate::base::TextViewStyle::default()
        .with_foreground(theme.foreground)
        .with_muted_foreground(theme.muted_foreground)
        .with_link(theme.link)
        .with_link_hover(theme.link_hover)
        .with_selection(theme.selection)
        .with_code_background(theme.muted)
        .with_border(theme.border)
        .with_code_block(code_block)
        .with_table(table)
        .with_table_head(table_head)
        .with_table_row_hover(theme.table_hover)
        .with_inline_code(gpui::HighlightStyle {
            background_color: Some(theme.accent),
            ..Default::default()
        })
        .with_dark(theme.is_dark())
}

fn install_text_view_defaults(style: crate::base::TextViewStyle, _dark: bool, cx: &mut App) {
    let defaults = crate::base::TextViewDefaults::new()
        .with_style(style)
        .with_inherit_text_color(true);
    defaults.install(cx);
}

#[derive(
    Debug, Clone, Copy, Default, PartialEq, PartialOrd, Eq, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    #[default]
    Light,
    Dark,
}

impl ThemeMode {
    #[inline(always)]
    pub fn is_dark(&self) -> bool {
        matches!(self, Self::Dark)
    }

    pub fn name(&self) -> &'static str {
        match self {
            ThemeMode::Light => "light",
            ThemeMode::Dark => "dark",
        }
    }
}

impl From<WindowAppearance> for ThemeMode {
    fn from(appearance: WindowAppearance) -> Self {
        match appearance {
            WindowAppearance::Dark | WindowAppearance::VibrantDark => Self::Dark,
            WindowAppearance::Light | WindowAppearance::VibrantLight => Self::Light,
        }
    }
}
