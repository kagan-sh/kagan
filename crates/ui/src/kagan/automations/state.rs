use crate::kagan::automations::draft::state::Draft;
use gpui::actions;
use gpui::{FocusHandle, SharedString, Subscription, Task};
use kg_domain::{Automation, AutomationId, Project};

pub(in crate::kagan) struct RowFocus {
    pub id: AutomationId,
    pub row: FocusHandle,
    pub switch: FocusHandle,
    pub menu: FocusHandle,
}

pub(in crate::kagan) struct Open {
    pub(super) automation: Option<Automation>,
    pub(super) edit: Draft,
    pub(super) runs: bool,
}

pub(in crate::kagan) struct Page {
    pub(in crate::kagan) frame: crate::ui_observe::FrameBounds,
    pub(in crate::kagan) rows: Vec<Automation>,
    pub(super) projects: Vec<Project>,
    pub(super) programs: Vec<String>,
    pub(in crate::kagan) open: Option<Open>,
    pub(in crate::kagan) focuses: Vec<RowFocus>,
    pub(super) note: Option<SharedString>,
    pub(super) focus: FocusHandle,
    pub(in crate::kagan) close_focus: FocusHandle,
    // The header's New automation, so the page's keyboard ring holds it too.
    pub(in crate::kagan) new_focus: FocusHandle,
    // The empty state's one action, so an empty page's keyboard ring holds both of its controls.
    pub(in crate::kagan) empty_focus: FocusHandle,
    // The `Open` button of each run listed under `All runs`, so the page's ring holds them.
    pub(in crate::kagan) runs_opens: Vec<FocusHandle>,
    pub(in crate::kagan) scroll: gpui::ScrollHandle,
    pub(in crate::kagan) load: Option<Task<()>>,
    pub(super) change: Option<Task<()>>,
    pub(in crate::kagan) _watch: Subscription,
}

impl gpui::EventEmitter<gpui::DismissEvent> for Page {}

actions!(
    automations,
    [Close, Back, NextField, PreviousField, OpenRow]
);

pub(in crate::kagan) const ROW_CONTEXT: &str = "AutomationRow";
