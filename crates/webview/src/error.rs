use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Io(String),
    #[error("unsupported window handle")]
    UnsupportedWindowHandle,
    #[error("the page must be created on the main thread")]
    NotMainThread,
    #[error("the data store is in use")]
    DataStoreInUse,
}

impl Error {
    pub(crate) fn io(message: impl fmt::Display) -> Self {
        Self::Io(message.to_string())
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) fn not_attached() -> Error {
    Error::io("the page is not attached to a window")
}
