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

use std::future::Future;
use std::sync::OnceLock;

pub use client::NoiseClient;
pub use client::NoiseClient as Client;
pub use client::ReceiptScope;
pub use error::ClientError;
pub use events::{ClientEvent, EventStream};
pub use kg_domain::HostProjection as HostSnapshot;
pub use kg_protocol::{AnswerTarget, ApprovalReceipt};
pub use noise::{NoiseConfig, PairOutcome};
pub use state::{ClientState, ConnectionState, PrefsSnapshot};

fn shared_runtime() -> Result<&'static tokio::runtime::Runtime, ClientError> {
    static RUNTIME: OnceLock<Result<tokio::runtime::Runtime, String>> = OnceLock::new();
    match RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(|error| error.to_string())
    }) {
        Ok(runtime) => Ok(runtime),
        Err(error) => Err(ClientError::Io(std::io::Error::other(error.clone()))),
    }
}

/// Runs a `kg-client` future on its shared Tokio runtime so non-Tokio callers (such as GPUI)
/// can await it without depending on Tokio directly.
///
/// # Errors
/// Returns [`ClientError`] when the runtime cannot be initialized or the task fails to join.
pub async fn run<T: Send + 'static>(
    future: impl Future<Output = T> + Send + 'static,
) -> Result<T, ClientError> {
    let runtime = shared_runtime()?;
    runtime
        .spawn(future)
        .await
        .map_err(|error| ClientError::Io(std::io::Error::other(error.to_string())))
}
