//! A GPUI-free JavaScript host for kagan plugins.

// rquickjs callbacks receive their arguments by value, and TextDecoder.decode takes its flags positionally.
#![expect(
    clippy::needless_pass_by_value,
    clippy::fn_params_excessive_bools,
    reason = "rquickjs callbacks receive owned arguments and the decoder takes its flags positionally"
)]

mod budget;
mod builtins;
mod error;
mod host;
mod resolver;
mod script;
#[cfg(test)]
mod tests;
mod timers;
mod value;

pub use error::ScriptError;
pub use host::{CallId, HostModule, HostModules, LogLevel};
pub use script::{Limits, Script};
pub use value::{Args, Value};
