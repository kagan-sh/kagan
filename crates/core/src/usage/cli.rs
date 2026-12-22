use std::ffi::OsString;
use std::path::PathBuf;
use std::time::Duration;

#[derive(Clone)]
pub(super) enum Search {
    Off,
    Login,
    #[cfg(any(test, feature = "test"))]
    Path {
        path: Option<OsString>,
        home: Option<PathBuf>,
    },
}

impl Search {
    pub(super) fn folders(&self) -> Option<(Option<OsString>, Option<PathBuf>)> {
        match self {
            Self::Off => None,
            Self::Login => Some((kg_process::user_path(), crate::host::program::user_home())),
            #[cfg(any(test, feature = "test"))]
            Self::Path { path, home } => Some((path.clone(), home.clone())),
        }
    }
}

#[derive(Clone)]
pub(super) struct Cli {
    pub(super) search: Search,
    pub(super) timeout: Duration,
}
