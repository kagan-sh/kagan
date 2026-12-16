mod chat;
mod drag;
mod pages;
pub(super) mod panels;
mod replace;
mod surfaces;
mod theme;
mod thread_chat;

#[cfg(unix)]
pub(in crate::tests) use surfaces::plugin_agent;
pub(in crate::tests) use surfaces::run;
pub(in crate::tests) use surfaces::tab_to;
