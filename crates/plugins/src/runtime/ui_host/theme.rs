use std::sync::{Mutex, OnceLock};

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

fn current() -> &'static Mutex<HostTheme> {
    static THEME: OnceLock<Mutex<HostTheme>> = OnceLock::new();
    THEME.get_or_init(|| Mutex::new(HostTheme::Light))
}

pub fn set_host_theme(theme: HostTheme) {
    *kg_process::lock(current()) = theme;
}

pub(crate) fn host_theme() -> HostTheme {
    *kg_process::lock(current())
}
