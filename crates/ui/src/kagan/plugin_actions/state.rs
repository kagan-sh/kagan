use crate::kagan::dispatch;
use gpui::actions;
use gpui::{Entity, Subscription, Task};
use kg_domain::{Listing, OutdatedPlugin, PluginId};
use kg_domain::{Op, PluginOp, RailAction};
use kg_kit::component::input::InputState;

pub(in crate::kagan) struct Updates {
    pub(in crate::kagan) plugins: Vec<OutdatedPlugin>,
    pub(in crate::kagan) failed: Vec<String>,
}

pub(in crate::kagan) struct Plugins {
    pub(in crate::kagan) updates: Option<Updates>,
    pub(in crate::kagan) note: Option<String>,
    pub(in crate::kagan) busy: bool,
    pub(in crate::kagan) source: Entity<InputState>,
    pub(in crate::kagan) form: bool,
    pub(in crate::kagan) expanded: Option<PluginId>,
    pub(in crate::kagan) logs: Option<(PluginId, String)>,
    pub(in crate::kagan) focus: Option<PluginId>,
    pub(in crate::kagan) index: Entity<InputState>,
    pub(in crate::kagan) index_error: Option<String>,
    pub(in crate::kagan) query: Entity<InputState>,
    pub(in crate::kagan) found: Option<(Vec<Listing>, Vec<String>)>,
    pub(super) load: Task<()>,
    pub(super) ops: Vec<Task<()>>,
    pub(super) _index_watch: Subscription,
    pub(super) _source_watch: Subscription,
}

actions!(
    plugins,
    [
        InstallPlugin,
        UpdatePlugin,
        ReloadPlugin,
        ShowPluginLogs,
        RemovePlugin,
        TogglePluginEnabled,
        TogglePluginDetails,
        ToggleInstallForm,
        AddIndex,
        SearchIndexes,
        CheckPluginUpdates,
        UpdateAllPlugins,
    ]
);

// Hiding and showing move a plugin's rail icons only. The plugin keeps running, and its surfaces
// still open from menus, kg and the command palette.
pub(crate) fn set_rail(plugin: PluginId, action: RailAction, cx: &mut gpui::App) {
    dispatch::logged(Op::Plugin(PluginOp::Rail { id: plugin, action }), cx);
}

pub(in crate::kagan) fn update_outcome(
    updated: &[PluginId],
    failed: &[String],
    needs_approval: &[PluginId],
) -> String {
    let mut parts = Vec::new();
    if !updated.is_empty() {
        let names: Vec<&str> = updated.iter().map(|id| id.0.as_str()).collect();
        parts.push(format!("Updated {}.", names.join(", ")));
    }
    parts.extend(failed.iter().map(|line| format!("Not updated: {line}.")));
    for id in needs_approval {
        parts.push(format!(
            "{} needs approval for new powers: update it alone to approve them.",
            id.0
        ));
    }
    if parts.is_empty() {
        "Nothing to update.".to_owned()
    } else {
        parts.join(" ")
    }
}
