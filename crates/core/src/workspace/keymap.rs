use kg_domain::Keymap;

use super::Workspace;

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
}
