use crate::kagan::preview::state::Preview;
use crate::{kagan::throttle::Throttle, terminal::TerminalView};
use gpui::{Entity, Subscription, Task};
use kg_domain::ThreadId;

pub(in crate::kagan) struct Tabs {
    pub(super) thread: Option<ThreadId>,
    pub(super) views: Vec<(u32, Entity<TerminalView>, Subscription)>,
    pub(in crate::kagan) browser: bool,
    pub(in crate::kagan) preview: Option<Preview>,
    pub(super) local: Option<String>,
    pub(super) looking: Option<Task<()>>,
    pub(super) link_throttle: Throttle,
    #[cfg(all(test, unix))]
    pub(in crate::kagan) link_loads: usize,
}
