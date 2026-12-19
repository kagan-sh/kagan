use std::{
    rc::Rc,
    sync::{Arc, LazyLock},
};

use super::{HighlightTheme, ThemeColor, ThemeConfig, ThemeMode, ThemeSet};

struct DefaultMode {
    config: ThemeConfig,
    colors: Arc<ThemeColor>,
    highlight: Arc<HighlightTheme>,
}

struct Defaults {
    light: DefaultMode,
    dark: DefaultMode,
}

static DEFAULTS: LazyLock<Defaults> = LazyLock::new(|| {
    let themes: Vec<ThemeConfig> =
        serde_json::from_str::<ThemeSet>(include_str!("./default-theme.json"))
            .expect("failed to parse the default theme")
            .themes;
    let build = |mode: ThemeMode| {
        let theme = themes
            .iter()
            .find(|theme| theme.mode == mode)
            .cloned()
            .expect("default theme set has light and dark entries");
        let mut colors = ThemeColor::default();
        colors.apply_config(&theme, &ThemeColor::default());
        let highlight = HighlightTheme {
            name: theme.name.to_string(),
            appearance: theme.mode,
            style: theme.highlight.clone().unwrap_or_default(),
        };
        DefaultMode {
            config: theme,
            colors: Arc::new(colors),
            highlight: Arc::new(highlight),
        }
    };
    Defaults {
        light: build(ThemeMode::Light),
        dark: build(ThemeMode::Dark),
    }
});

fn mode(mode: ThemeMode) -> &'static DefaultMode {
    match mode {
        ThemeMode::Light => &DEFAULTS.light,
        ThemeMode::Dark => &DEFAULTS.dark,
    }
}

pub(super) fn config(mode_: ThemeMode) -> Rc<ThemeConfig> {
    Rc::new(mode(mode_).config.clone())
}

pub(super) fn colors(mode_: ThemeMode) -> (Arc<ThemeColor>, Arc<HighlightTheme>) {
    let default = mode(mode_);
    (default.colors.clone(), default.highlight.clone())
}
