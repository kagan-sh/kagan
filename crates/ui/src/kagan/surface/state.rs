use crate::kagan::layout::Layout;
use crate::kagan::right::state::Tab;
use crate::kagan::surface::slot::Slot;
use gpui::Subscription;
use gpui::actions;
use kg_domain::PluginId;
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone)]
pub(in crate::kagan) struct OpenSurface {
    pub plugin: PluginId,
    pub id: String,
}

#[derive(Default)]
pub(in crate::kagan) struct SlotState {
    pub(in crate::kagan) tool: Option<Slot>,
    pub(in crate::kagan) replaced: Replaced,
    pub(in crate::kagan) surface_check: Option<Check>,
    pub(in crate::kagan) surface_epoch: u64,
    // While a surface open or close waits for its frame, sidebar and collapse preferences stay as they were.
    pub(in crate::kagan) surface_hold: bool,
    pub(in crate::kagan) plugin_watch: Option<Subscription>,
    pub(in crate::kagan) host_events: Vec<Subscription>,
}

pub(super) struct Hold {
    pub(super) tool: Option<Slot>,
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
    pub(super) plugin: Option<PluginId>,
    pub(super) props: Option<Value>,
    pub(super) focus: Focus,
}

pub(super) enum Focus {
    Page,
    Tool,
    Right,
    Work,
}

// Which plugin fills each slot. Only the person's choice fills one; any failure empties it and
// saves the built-in, so a later install, update, enable or reload never brings the plugin back.
#[derive(Default)]
pub(in crate::kagan) struct Replaced {
    pub(in crate::kagan) chosen: BTreeMap<kg_domain::Slot, PluginId>,
    pub(in crate::kagan) mounted: BTreeMap<kg_domain::Slot, Slot>,
    // A choice made here wins over a saved one still being read.
    pub(in crate::kagan) epoch: u64,
    pub(in crate::kagan) delivered: Option<(PluginId, serde_json::Value)>,
}

actions!(surface, [ClosePage]);
