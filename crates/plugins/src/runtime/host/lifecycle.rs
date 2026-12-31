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
        if let Some(active) = self.active.get(id) {
            active.abort_driver();
        }
        self.running_commands.remove(id);
        self.command_states.remove(id);
        if let Some(strip) = crate::PluginStrip::global(&()) {
            strip.clear_id(id);
        }
        if let Some(ui) = HostUi::global(&()) {
            ui.unload(id);
        }
        if let Some(active) = self.active.get_mut(id) {
            active.close();
        }
        if !self
            .active
            .iter()
            .any(|(other, active)| other != id && active.subscribes("turn.ended"))
        {
            self.turn_assistant.clear();
        }
    }
}
