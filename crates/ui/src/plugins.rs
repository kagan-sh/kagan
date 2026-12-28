#[cfg(feature = "desktop")]
mod bindings;
#[cfg(feature = "desktop")]
mod dispatch;
#[cfg(feature = "desktop")]
pub(crate) mod keys;

pub(crate) const THREAD: &str = "thread";
pub(crate) const PROJECT: &str = "project";

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Refused {
    pub(crate) action: String,
    pub(crate) key: String,
    pub(crate) why: Why,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Why {
    #[cfg(feature = "desktop")]
    Taken(String),
    #[cfg(feature = "desktop")]
    Unreadable(String),
}

#[cfg(feature = "desktop")]
pub(crate) use bindings::{init, rebind, refused};
#[cfg(feature = "desktop")]
pub(crate) use dispatch::install_dispatch;
#[cfg(feature = "desktop")]
pub(crate) use keys::host_window;

#[cfg(not(feature = "desktop"))]
pub(crate) fn rebind(_: &mut gpui::App) {}

#[cfg(not(feature = "desktop"))]
pub(crate) fn refused(_: &gpui::App) -> Vec<Refused> {
    Vec::new()
}
