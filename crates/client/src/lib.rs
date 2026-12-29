#![forbid(unsafe_code)]

mod client;
mod error;
mod events;
mod noise;
mod policy;
mod state;
#[cfg(test)]
mod tests;
mod transport;

pub use client::NoiseClient;
pub use client::NoiseClient as Client;
pub use client::ReceiptScope;
pub use error::ClientError;
pub use events::{ClientEvent, EventStream};
pub use kg_domain::HostProjection as HostSnapshot;
pub use kg_protocol::{AnswerTarget, ApprovalReceipt};
pub use noise::{NoiseConfig, PairOutcome};
pub use state::{ClientState, PrefsSnapshot};
