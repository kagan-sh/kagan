use crate::kagan::browser::tab::BrowserTabs;
use gpui::{Entity, FocusHandle, Subscription};
use gpui::{Pixels, Point};
use kg_domain::{BrowserSnapshot, ThreadId};
use kg_kit::component::{input::InputState, menu::PopupMenu};
use std::{collections::HashMap, time::Instant};

pub(in crate::kagan) struct Agent {
    pub(in crate::kagan) thread: ThreadId,
    pub(in crate::kagan) url: String,
    pub(in crate::kagan) used: Instant,
}

#[derive(Default)]
pub(in crate::kagan) struct ThreadBrowser {
    pub(in crate::kagan) tabs: BrowserTabs,
    pub(in crate::kagan) agent: Option<Agent>,
    pub(in crate::kagan) snapshots: HashMap<u32, BrowserSnapshot>,
    pub(in crate::kagan) follow: u64,
}

pub(in crate::kagan) struct Browser {
    pub(super) address: Entity<InputState>,
    // Whether the page was last told to show. Tests read it, since they build no native page.
    #[cfg(test)]
    pub(in crate::kagan) shown: bool,
    #[cfg(test)]
    pub(in crate::kagan) active: Option<ThreadId>,
    pub(super) driven_focus: FocusHandle,
    pub(in crate::kagan) menu: Option<(Entity<PopupMenu>, Subscription)>,
    pub(super) _enter: Subscription,
    pub(in crate::kagan) sessions: HashMap<ThreadId, ThreadBrowser>,
    pub(in crate::kagan) scratch: ThreadBrowser,
    pub(super) clock: u64,
    pub(super) touched: HashMap<ThreadId, u64>,
}

pub(in crate::kagan) struct LinkMenu {
    pub(super) menu: Entity<PopupMenu>,
    pub(super) at: Point<Pixels>,
    pub(super) _dismiss: Subscription,
}
