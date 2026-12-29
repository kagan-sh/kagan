use std::sync::Arc;

use gpui::{App, Task};
use kg_domain::{Grid, HostProjection, Op, OpError, OpResult, ThreadId};

/// The host seam portable views read and write through.
///
/// The desktop shell implements it over an in-process workspace or a remote
/// Noise connection, and a mobile shell can implement the same surface without
/// depending on `kg-core`. Views need only this seam to render host state and
/// send operations.
pub trait UiClient {
    /// Reads the current host projection.
    fn snapshot(&self, cx: &App) -> Arc<HostProjection>;

    /// Dispatches one operation to the host.
    fn dispatch(&self, op: Op, cx: &mut App) -> Task<Result<OpResult, OpError>>;

    /// Returns the cached grid for a thread's terminal.
    fn grid(&self, thread: &ThreadId, terminal: Option<u32>, cx: &App) -> Option<Arc<Grid>>;

    /// Reports whether the host is reached over a remote connection.
    fn is_remote(&self) -> bool;

    /// Starts watching a thread's event stream.
    fn watch_thread(&self, thread: &ThreadId);

    /// Stops watching a thread's event stream.
    fn unwatch_thread(&self, thread: &ThreadId);
}
