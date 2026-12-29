#![forbid(unsafe_code)]
#![expect(
    missing_debug_implementations,
    clippy::return_self_not_must_use,
    reason = "GPUI elements and shared primitives hold non-Debug handles; builder setters are chained"
)]

pub mod approval;
pub mod brand;
pub mod chat;
pub mod design;
pub mod details;
pub mod terminal;
pub mod theme;
pub mod thread_list;
pub mod ui_client;
pub mod ui_observe;
pub mod ui_registry;

pub use ui_client::UiClient;
