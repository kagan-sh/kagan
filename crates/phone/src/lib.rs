pub mod client;
pub mod navigation;
pub mod pairing;
pub mod scanner;
pub mod state;
pub mod theme;
pub mod view;

pub use client::{ConnectionState, PhoneError, RemoteSession};
pub use navigation::{RootTab, Route, ThreadTab};
pub use pairing::{
    DeviceCredentials, PairingLinkOutcome, PairingRequest, PairingStatus, ReadyPair,
};
pub use scanner::{CAMERA_UNAVAILABLE_MESSAGE, QrScanResult};
pub use state::{PhoneModel, ThreadFilter};
pub use theme::{PhoneThemeId, PhoneThemeSource, ThemeChoice};
pub use view::PhoneApp;

#[cfg(test)]
mod tests;
