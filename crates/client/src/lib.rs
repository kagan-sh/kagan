#![forbid(unsafe_code)]

mod client;
mod error;
mod noise;
mod state;
#[cfg(test)]
mod tests;
mod transport;

pub use client::NoiseClient;
pub use client::NoiseClient as Client;
pub use client::ReceiptScope;
pub use error::ClientError;
pub use kg_domain::HostProjection as HostSnapshot;
pub use kg_protocol::{AnswerTarget, ApprovalReceipt};
pub use noise::NoiseConfig;
pub use noise::NoiseConfig as NoiseTcp;
pub use state::ClientState;
pub use transport::{ClientEvent, EventStream};
