use gpui::{Entity, FocusHandle, ScrollHandle, Subscription, Task, actions};
use kg_domain::Thread;
use kg_domain::Visibility;
use kg_kit::component::input::InputState;

actions!(archived, [OpenArchivedRow]);

pub(in crate::kagan) enum List {
    Loading,
    Listed(Vec<Thread>),
}

pub(in crate::kagan) struct Page {
    pub(super) close_focus: FocusHandle,
    pub(super) delete_focus: FocusHandle,
    pub(in crate::kagan) load: Task<()>,
    pub(in crate::kagan) query: Entity<InputState>,
    pub(super) rows: Vec<FocusHandle>,
    pub(in crate::kagan) scroll: ScrollHandle,
    pub(super) focus_on_load: bool,
    pub(super) was_empty: bool,
    pub(super) deleting: bool,
    pub(in crate::kagan) _watch: Subscription,
}

pub(in crate::kagan) fn in_archived_list(thread: &Thread) -> bool {
    thread.visibility == Visibility::Visible && thread.archived_at.is_some()
}
