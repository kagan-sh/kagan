#![forbid(unsafe_code)]

pub mod client;
pub mod navigation;
pub mod pairing;
pub mod state;
pub mod view;

pub use client::{ConnectionState, PhoneError, RemoteSession};
pub use navigation::{Route, ThreadTab};
pub use pairing::{DeviceCredentials, PairingRequest, PairingStatus};
pub use state::PhoneModel;
pub use view::PhoneApp;

#[cfg(test)]
mod tests;
