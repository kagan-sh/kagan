use tokio::sync::oneshot;

use crate::host::database::Result;

#[derive(Default)]
pub(crate) struct Refresh {
    pub(crate) generation: u64,
    pub(super) running: bool,
    pub(super) calls: u64,
    pub(super) waiters: Vec<(u64, oneshot::Sender<Result<()>>)>,
}
