use kg_domain::PluginId;

use super::{HostCx, PluginHost};
use crate::HostUi;

impl PluginHost {
    pub(crate) fn mark_started(&mut self, cx: &mut HostCx) {
        self.started = true;
        for waiter in self.started_waiters.drain(..) {
            let _ = waiter.send(());
        }
        cx.notify();
    }

    pub(crate) fn unload(&mut self, id: &PluginId, _cx: &mut HostCx) {
        self.running_commands.remove(id);
        self.command_states.remove(id);
        if let Some(strip) = crate::PluginStrip::global(&()) {
            strip.clear_id(id);
        }
        if let Some(ui) = HostUi::global(&()) {
            ui.unload(id);
        }
        let watcher = self.watcher.clone();
        if let Some(active) = self.active.get_mut(id) {
            if let Some(loading) = active.loading.take() {
                loading.close(&watcher);
            }
            if let Some(loaded) = active.loaded.take() {
                loaded.jobs.close();
                loaded.downloads.close();
                loaded.watches.close(&watcher);
                loaded.processes.close();
            }
        }
    }
}
