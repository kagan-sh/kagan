use gpui::{App, AppContext as _, Entity, Global};

pub(crate) struct PluginNotify {
    pub(crate) generation: u64,
}

struct PluginNotifyGlobal(Entity<PluginNotify>);
impl Global for PluginNotifyGlobal {}

struct PluginStripNotifyGlobal(Entity<PluginNotify>);
impl Global for PluginStripNotifyGlobal {}

fn spawn_notify(cx: &mut App, changes: async_channel::Receiver<()>) -> Entity<PluginNotify> {
    let entity = cx.new(|_| PluginNotify { generation: 0 });
    let weak = entity.downgrade();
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
    entity
}

pub(crate) fn notify_entity(cx: &mut App) -> Entity<PluginNotify> {
    if let Some(global) = cx.try_global::<PluginNotifyGlobal>() {
        return global.0.clone();
    }
    let entity = spawn_notify(cx, kg_plugins::subscribe_changes());
    cx.set_global(PluginNotifyGlobal(entity.clone()));
    entity
}

pub(crate) fn strip_notify_entity(cx: &mut App) -> Entity<PluginNotify> {
    if let Some(global) = cx.try_global::<PluginStripNotifyGlobal>() {
        return global.0.clone();
    }
    let entity = spawn_notify(cx, kg_plugins::subscribe_strip_changes());
    cx.set_global(PluginStripNotifyGlobal(entity.clone()));
    entity
}
