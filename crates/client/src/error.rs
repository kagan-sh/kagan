use std::io;

use kg_domain::OpError;
use kg_protocol::{CryptoError, ProtocolError};

/// Client connection and protocol errors.
#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    /// No live encrypted session.

    #[error("not connected to the host")]
    NotConnected,
    #[error("the client is closed")]
    Closed,
    #[error("the connection to the host was lost")]
    Disconnected,
    #[error("the host identity does not match the pinned key")]
    HostMismatch,
    #[error("unsupported protocol version {found}")]
    ProtocolVersion { found: u32 },
    #[error("connection timed out")]
    Timeout,
    #[error("the client outbound queue is full")]
    QueueFull,
    #[error("the pairing uri has no network endpoint")]
    NoEndpoint,
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Protocol(#[from] ProtocolError),
    #[error(transparent)]
    Crypto(#[from] CryptoError),
    #[error(transparent)]
    Host(#[from] OpError),
}
