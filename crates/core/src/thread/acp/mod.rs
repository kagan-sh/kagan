mod attach;
mod client;
mod consume;
mod cursor;
mod end;
#[cfg(any(test, feature = "test"))]
pub(crate) mod fake;
mod guard;
mod launch;
pub(crate) mod map;
mod mention;
pub(crate) mod ops;
pub(crate) mod option;
mod permission;
mod pi;
pub(crate) mod prompt;
mod proto;
mod seen;
pub(crate) mod send;
mod session;
mod transport;
pub(crate) mod wire;

#[cfg(test)]
#[path = "acp_test.rs"]
mod tests;
