use std::sync::Arc;

use gpui::{App, Task};
use kg_domain::{Grid, HostProjection, Op, OpError, OpResult, ThreadId};

/// The host seam portable views read and write through.
///
/// The desktop shell implements it over an in-process workspace or a remote
/// connection, and a mobile shell can implement the same surface without
/// depending on `kg-core`.
pub trait UiClient {
    /// Reads the current host projection.
    fn snapshot(&self) -> Arc<HostProjection>;

    /// Returns the cached grid for a thread's terminal.
    fn grid(&self, thread_id: &ThreadId, terminal: Option<u32>) -> Option<Arc<Grid>>;

    /// Reports whether the host is reached over a remote connection.
    fn is_remote(&self) -> bool;

    /// Dispatches one operation to the host.
    fn dispatch(&self, op: Op, cx: &mut App) -> Task<Result<OpResult, OpError>>;

    /// Starts watching a thread's event stream.
    fn watch_thread(&self, thread_id: &ThreadId);

    /// Stops watching a thread's event stream.
    fn unwatch_thread(&self, thread_id: &ThreadId);

    /// Starts watching a terminal's screen.
    fn watch_terminal(&self, thread_id: &ThreadId, terminal: Option<u32>, cx: &mut App);

    /// Stops watching a terminal's screen.
    fn unwatch_terminal(&self, thread_id: &ThreadId, terminal: Option<u32>);
}
