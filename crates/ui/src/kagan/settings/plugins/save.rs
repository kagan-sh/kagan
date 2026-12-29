use crate::kagan::{
    Kagan,
    settings::plugins::state::{Change, Drafts},
};
use gpui::{App, WeakEntity};
use kg_domain::PluginId;

pub(in crate::kagan::settings) fn save_value(
    kagan: &WeakEntity<Kagan>,
    scope: String,
    plugin: PluginId,
    key: String,
    change: Change,
    cx: &mut App,
) {
    let _ = kagan.update(cx, |kagan, cx| {
        kagan
            .settings
            .drafts
            .begin(scope, plugin, key, change, None, cx);
    });
}

pub(in crate::kagan::settings) fn forget_queued(drafts: &mut Drafts, scope: &str) {
    if let Some(lane) = drafts.lane.get_mut(scope) {
        lane.queued = None;
    }
}
