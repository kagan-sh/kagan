use gpui::App;
use gpui::SharedString;
use gpui::{Entity, FontFallbacks, Subscription, Task};
use kg_core::Look;
use kg_core::{Palette, ThemeFile};
use kg_domain::ThemeSettings;
use kg_kit::component::ThemeMode;
use std::path::PathBuf;

/// The families the window draws with: the UI text, and the mono text (terminal, code and diffs).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Families {
    pub(crate) ui: SharedString,
    pub(crate) mono: SharedString,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    Builtin,
    User,
    #[cfg(feature = "desktop")]
    Plugin(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CatalogEntry {
    pub(crate) id: String,
    pub(crate) source: Source,
    pub(crate) file: Result<ThemeFile, String>,
}

pub(crate) struct Notice(pub(crate) String);

pub(crate) struct ThemeState {
    pub(crate) catalog: Vec<CatalogEntry>,
    pub(crate) settings: ThemeSettings,
    pub(crate) density: Density,
    /// Families that can set Latin text: symbol and emoji faces are left out.
    pub(crate) installed_fonts: Vec<String>,
    /// The text families whose letters all share one width.
    pub(crate) monospace_fonts: Vec<String>,
    pub(super) all_fonts: Vec<String>,
    // Built when the fonts or the preferences load, not per frame.
    pub(super) icon_fonts: Option<FontFallbacks>,
    pub(super) font_prefs: FontPrefs,
    // The card's id and theme while a card previews; the saved theme is `applied`.
    pub(super) preview: Option<(String, ThemeFile)>,
    pub(super) focus_preview: bool,
    pub(super) hover: Option<String>,
    pub(super) hover_task: Option<Task<()>>,
    pub(crate) palette: Palette,
    pub(crate) error: Option<String>,
    pub(super) dir: PathBuf,
    pub(super) user: Vec<CatalogEntry>,
    pub(super) plugins: Vec<CatalogEntry>,
    pub(super) applied: ThemeFile,
    pub(crate) applied_id: Option<String>,
    pub(super) builtins: Vec<CatalogEntry>,
    pub(super) system: ThemeMode,
    pub(crate) mode: ThemeMode,
    pub(super) _watch: Task<()>,
    pub(super) _changed: Subscription,
    #[cfg(feature = "desktop")]
    pub(super) plugins_changed: Option<Subscription>,
    pub(super) load: Task<()>,
    pub(super) fonts_load: Task<()>,
    pub(super) loading: bool,
    pub(super) reload_after_load: bool,
}

pub(super) struct ThemeOwner(pub(super) Entity<ThemeState>);

/// How close the rows and the spacing sit. The theme file sets the default; this scales it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Density {
    Compact,
    #[default]
    Default,
    Roomy,
}

/// The font names the person saved. An empty name is the theme's own font.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct FontPrefs {
    pub(crate) ui: String,
    pub(crate) terminal: String,
}

/// Bridges the desktop theme state into the portable UI theme source.
pub(crate) struct UiThemeSource(pub(crate) gpui::WeakEntity<ThemeState>);

impl kg_ui_shared::theme::ThemeSource for UiThemeSource {
    fn palette(&self, cx: &App) -> Palette {
        self.0
            .upgrade()
            .map_or_else(kg_ui_shared::theme::palette::fallback, |state| {
                state.read(cx).palette.clone()
            })
    }

    fn look(&self, cx: &App) -> Look {
        self.0
            .upgrade()
            .map_or_else(Look::default, |state| state.read(cx).look())
    }

    fn mode(&self, cx: &App) -> ThemeMode {
        self.0
            .upgrade()
            .map_or(ThemeMode::Dark, |state| state.read(cx).mode)
    }

    fn icon_fonts(&self, cx: &App) -> Option<FontFallbacks> {
        self.0
            .upgrade()
            .and_then(|state| state.read(cx).icon_fonts().cloned())
    }
}
