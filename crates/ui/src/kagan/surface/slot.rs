use gpui::App;
use gpui::{FocusHandle, Task};
use kg_domain::{PluginId, SurfacePlacement};

pub(in crate::kagan) struct Slot {
    pub(in crate::kagan) id: String,
    pub(in crate::kagan) plugin: PluginId,
    pub(in crate::kagan) contribution: String,
    pub(in crate::kagan) title: String,
    pub(in crate::kagan) details: bool,
    pub(in crate::kagan) follows_thread: bool,
    pub(in crate::kagan) web: Option<String>,
    pub(in crate::kagan) error: Option<String>,
    pub(in crate::kagan) generation: u64,
    pub(in crate::kagan) focus: FocusHandle,
    pub(super) _mount: Option<Task<()>>,
}

pub(in crate::kagan) struct Declared {
    pub(in crate::kagan) plugin: PluginId,
    pub(in crate::kagan) id: String,
    pub(in crate::kagan) title: String,
    pub(super) placement: SurfacePlacement,
    pub(super) follows_thread: bool,
}

// A web page fills its panel: no padding and no scroll of its own.
pub(in crate::kagan) fn fills(slot: &Slot, _cx: &App) -> bool {
    slot.web.is_some()
}

pub(in crate::kagan) fn body_id(id: &str) -> String {
    format!("{id}-body")
}

pub(in crate::kagan) fn find_declared(plugin: &PluginId, id: &str, cx: &App) -> Option<Declared> {
    panels(cx)
        .into_iter()
        .find(|item| item.plugin == *plugin && item.id == id)
}

pub(super) fn panels(cx: &App) -> Vec<Declared> {
    #[cfg(feature = "desktop")]
    {
        let Ok(list) = kg_plugins::contributions(cx) else {
            return Vec::new();
        };
        list.into_iter()
            .flat_map(|(plugin, ui)| {
                ui.panels
                    .iter()
                    .filter(|panel| panel.replaces.is_none())
                    .map(|panel| Declared::from(plugin.clone(), panel))
                    .collect::<Vec<_>>()
            })
            .collect()
    }
    #[cfg(not(feature = "desktop"))]
    {
        let _ = cx;
        Vec::new()
    }
}
