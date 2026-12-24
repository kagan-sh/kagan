use gpui::{App, AppContext as _, Entity, Global};

pub(crate) struct PluginNotify {
    pub(crate) generation: u64,
}

struct PluginNotifyGlobal(Entity<PluginNotify>);
impl Global for PluginNotifyGlobal {}

pub(crate) fn notify_entity(cx: &mut App) -> Entity<PluginNotify> {
    if let Some(global) = cx.try_global::<PluginNotifyGlobal>() {
        return global.0.clone();
    }
    let entity = cx.new(|_| PluginNotify { generation: 0 });
    let weak = entity.downgrade();
    let changes = kg_plugins::subscribe_changes();
    cx.spawn(async move |cx| {
        while changes.recv().await.is_ok() {
            if weak
                .update(cx, |state, cx| {
                    state.generation += 1;
                    cx.notify();
                })
                .is_err()
            {
                break;
            }
        }
    })
    .detach();
    cx.set_global(PluginNotifyGlobal(entity.clone()));
    entity
}
