use crate::kagan::screen::state::Center;
use crate::kagan::{rules::RulesEditor, variables::Variables};
use crate::ui_observe::FrameBounds;
use gpui::{Entity, FocusHandle, ScrollHandle, SharedString, Task};
use kg_domain::{Program, ProjectId};

pub(in crate::kagan) struct Page {
    pub(in crate::kagan) frame: FrameBounds,
    pub(in crate::kagan) project: ProjectId,
    pub(super) covered: Option<Center>,
    pub(super) name: SharedString,
    pub(super) program: Option<String>,
    pub(in crate::kagan) programs: Vec<Program>,
    // The program list has come back, so an unknown stored program can be named as missing.
    pub(super) programs_loaded: bool,
    pub(in crate::kagan) focus: FocusHandle,
    pub(in crate::kagan) close_focus: FocusHandle,
    pub(super) variables: Entity<Variables>,
    pub(super) rules: Entity<RulesEditor>,
    pub(in crate::kagan) scroll: ScrollHandle,
    pub(in crate::kagan) note: Option<SharedString>,
    // Each task is kept while it runs; dropping one cancels it.
    pub(in crate::kagan) load: Option<Task<()>>,
    pub(in crate::kagan) change: Option<Task<()>>,
}
