use gpui_kit::Context;

use super::{Workspace, WorkspaceEvent};

impl Workspace {
    /// Reads the keymap file again after something outside the window edited it.
    pub fn reload_keymap(&mut self, cx: &mut Context<Self>) {
        let path = crate::settings::keymap_file(&self.data_dir);
        let Ok(Some(keymap)) = crate::settings::read_keymap_file(&path) else {
            return;
        };
        if keymap == self.keymap {
            return;
        }
        self.keymap = keymap;
        cx.emit(WorkspaceEvent::Changed);
        cx.notify();
    }
}
