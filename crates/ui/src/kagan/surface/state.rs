use crate::kagan::layout::Layout;
use crate::kagan::right::state::Tab;
use crate::kagan::surface::slot::Slot;
#[cfg(feature = "desktop")]
use gpui::Subscription;
use gpui::actions;
use kg_domain::PluginId;
#[cfg(feature = "desktop")]
use serde_json::Value;

#[derive(Clone)]
pub(in crate::kagan) struct OpenSurface {
    pub plugin: PluginId,
    pub id: String,
}

#[derive(Default)]
pub(in crate::kagan) struct SlotState {
    pub(in crate::kagan) tool: Option<Slot>,
    pub(in crate::kagan) footer: Option<Slot>,
    pub(in crate::kagan) surface_check: Option<Check>,
    pub(in crate::kagan) surface_epoch: u64,
    // While a surface open or close waits for its frame, sidebar and collapse preferences stay as they were.
    pub(in crate::kagan) surface_hold: bool,
    #[cfg(feature = "desktop")]
    pub(in crate::kagan) plugin_watch: Option<Subscription>,
    #[cfg(feature = "desktop")]
    pub(in crate::kagan) host_events: Vec<Subscription>,
}

pub(super) struct Hold {
    pub(super) tool: Option<Slot>,
    pub(super) footer: Option<Slot>,
    pub(super) slots: Vec<Slot>,
    pub(super) tab: Option<Tab>,
    pub(super) open: bool,
    pub(super) layout: Layout,
}

pub(in crate::kagan) struct Check {
    pub(super) hold: Hold,
    pub(super) expect: Expect,
    pub(super) epoch: u64,
}

pub(super) struct Expect {
    pub(super) id: String,
    pub(super) present: bool,
    #[cfg(feature = "desktop")]
    pub(super) plugin: Option<PluginId>,
    #[cfg(feature = "desktop")]
    pub(super) props: Option<Value>,
    pub(super) focus: Focus,
}

pub(super) enum Focus {
    Page,
    Tool,
    Footer,
    FooterClose(String),
    Right,
    Work,
}

actions!(surface, [ClosePage]);
