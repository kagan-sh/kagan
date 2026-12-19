mod chat;
mod fixture;
mod pages;
pub(super) mod panels;
mod replace;
mod surfaces;
mod theme;

pub(in crate::tests) use fixture::{
    command_plugin_source, insert_plugin, install_plugin, plugin, write_plugin, write_plugin_files,
};
#[cfg(unix)]
pub(in crate::tests) use surfaces::plugin_agent;
pub(in crate::tests) use surfaces::run;
pub(in crate::tests) use surfaces::tab_to;
