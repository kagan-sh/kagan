use gpui::{App, Global};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HostTheme {
    #[default]
    Light,
    Dark,
}

impl HostTheme {
    #[must_use]
    pub fn mode(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }
}

struct HostThemeReader(Box<dyn Fn(&App) -> HostTheme>);
impl Global for HostThemeReader {}

pub fn set_host_theme(cx: &mut App, read: impl Fn(&App) -> HostTheme + 'static) {
    cx.set_global(HostThemeReader(Box::new(read)));
}

pub(super) fn host_theme(cx: &App) -> HostTheme {
    cx.try_global::<HostThemeReader>()
        .map_or_default(|reader| (reader.0)(cx))
}
