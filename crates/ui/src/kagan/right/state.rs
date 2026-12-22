use crate::kagan::surface::slot::{Declared, Slot};
use gpui::{Action, actions};
use kg_domain::{PluginId, ThreadId};
use std::collections::BTreeMap;

pub(in crate::kagan) struct Sidebar {
    pub(in crate::kagan) slots: Vec<Slot>,
    pub(in crate::kagan) tab: Option<Tab>,
    // Whether the column is drawn for the shown thread. A thread starts at `default_open`, and the
    // toggle opens or closes it for that thread alone.
    pub(in crate::kagan) open: bool,
    pub(in crate::kagan) default_open: bool,
    pub(in crate::kagan) worktrees: BTreeMap<String, std::path::PathBuf>,
    // The thread the live record belongs to, and the records of the threads left behind.
    pub(super) thread: Option<ThreadId>,
    pub(super) parked: BTreeMap<Option<ThreadId>, Panel>,
    pub(in crate::kagan) menu: Option<(
        gpui::Entity<kg_kit::component::menu::PopupMenu>,
        gpui::Subscription,
    )>,
    pub(in crate::kagan) scroll: gpui::ScrollHandle,
    pub(in crate::kagan) fill: Fill,
    pub(in crate::kagan) panels: Vec<Declared>,
    pub(in crate::kagan) toggle_focus: gpui::FocusHandle,
    pub(in crate::kagan) overflow_menu: Option<(
        gpui::Entity<kg_kit::component::menu::PopupMenu>,
        gpui::Subscription,
    )>,
    pub(in crate::kagan) overflow_focus: gpui::FocusHandle,
    pub(in crate::kagan) add_focus: gpui::FocusHandle,
    // The whole panel, for the section keys, and the tab headers the keyboard can land on.
    pub(in crate::kagan) panel_focus: gpui::FocusHandle,
    pub(in crate::kagan) headers: std::collections::BTreeMap<String, gpui::FocusHandle>,
}

// One thread's right panel. Only its descriptors are kept while another thread is shown: the
// mounted views go with the thread, so no view is ever handed another thread's context, and a
// thread that comes back mounts its tabs again with its own.
#[derive(Default)]
pub(super) struct Panel {
    pub(super) open: bool,
    pub(super) tab: Option<Tab>,
    pub(super) tabs: Vec<OpenPanel>,
    pub(super) worktrees: BTreeMap<String, std::path::PathBuf>,
}

pub(super) struct OpenPanel {
    pub(super) plugin: PluginId,
    pub(super) contribution: String,
    pub(super) details: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::kagan) enum Fill {
    Column,
    Window,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::kagan) enum Tab {
    Questions,
    Changes,
    Details,
    Browser,
    Terminal(u32),
    Preview,
    Plugin(String),
}

pub(in crate::kagan) fn header_focus(id: &str) -> String {
    format!("{id}-header-focus")
}

#[derive(Clone, PartialEq, Eq, Action)]
#[action(namespace = right, no_json)]
pub(in crate::kagan) struct ToggleDetails {
    pub(in crate::kagan) panel: String,
}

actions!(right, [ActivatePanelHeader, ToggleFill]);

pub(in crate::kagan) const DOOR_CONTEXT: &str = "PanelsDoor";

pub(in crate::kagan) const FULL_CONTEXT: &str = "FullScreenDoor";

pub(in crate::kagan) const BUILT_IN: [(Tab, &str); 3] = [
    (Tab::Questions, "Questions"),
    (Tab::Changes, "Changes"),
    (Tab::Details, "Details"),
];

pub(in crate::kagan) fn plugin_panel_id(plugin: &PluginId, panel: &str) -> String {
    format!("panel-{}-{panel}", plugin.0)
}
