pub mod client;
pub mod media_picker;
pub mod navigation;
pub mod pairing;
pub mod scanner;
pub mod state;
pub mod theme;
pub mod view;

pub use client::{ConnectionState, PhoneError, RemoteSession};
pub use media_picker::{MEDIA_UNAVAILABLE_MESSAGE, MediaPickResult};
pub use navigation::{RootTab, Route, ThreadTab};
pub use pairing::{
    DeviceCredentials, KEYCHAIN_URL, PairingLinkOutcome, PairingRequest, PairingStatus, ReadyPair,
};
pub use scanner::{CAMERA_UNAVAILABLE_MESSAGE, QrScanResult};
pub use state::{PhoneModel, ThreadFilter, ThreadsCache};
pub use theme::{PhoneThemeId, PhoneThemeSource, ThemeChoice};
pub use view::PhoneApp;

#[cfg(test)]
mod tests;
