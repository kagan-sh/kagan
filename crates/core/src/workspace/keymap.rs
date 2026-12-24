use gpui::Context;
use kg_domain::Keymap;

use crate::workspace::core::{Workspace, WorkspaceEvent};

impl Workspace {
    /// Built-in shortcut overrides last read or written by a keymap operation.
    #[must_use]
    pub fn keymap(&self) -> &Keymap {
        &self.keymap
    }

    /// Why the keymap file could not be read, when it could not.
    #[must_use]
    pub fn keymap_error(&self) -> Option<&str> {
        self.keymap_error.as_deref()
    }

    pub(crate) fn set_keymap(&mut self, keymap: Keymap, error: Option<String>) {
        self.keymap = keymap;
        self.keymap_error = error;
    }

    /// Reads the keymap file again after something outside the window edited it. A file it cannot
    /// read keeps the last map and its error, which Settings shows; a deleted file means defaults.
    pub fn reload_keymap(&mut self, cx: &mut Context<Self>) {
        let path = crate::settings::keymap_file(&self.data_dir);
        let (keymap, error) = match crate::settings::read_keymap_file(&path) {
            Ok(Some(keymap)) => (keymap, None),
            Ok(None) => (Keymap::default(), None),
            Err(error) => (self.keymap.clone(), Some(error.to_string())),
        };
        if keymap == self.keymap && error == self.keymap_error {
            return;
        }
        self.keymap = keymap;
        self.keymap_error = error;
        cx.emit(WorkspaceEvent::Changed);
        cx.notify();
    }
}
