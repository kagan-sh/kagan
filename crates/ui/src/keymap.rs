mod ops;
mod store;

use kg_core::WorkspaceHandle;
use kg_domain::{Keymap, OpError};

#[cfg(test)]
pub(crate) use store::{chord_at, collisions, keymap_conflict};
pub(crate) use store::{fixed_owner, keymap_file, keymap_warnings, read_keymap_file};

pub fn install(workspace: &WorkspaceHandle) {
    if let Err(error) = workspace.set_keymap_handler(ops::run) {
        kg_core::log::error(format_args!("could not install keymap operations: {error}"));
    }
    if let Err(error) = reload(workspace) {
        kg_core::log::error(format_args!("could not read the keymap file: {error}"));
    }
}

pub(crate) fn reload(workspace: &WorkspaceHandle) -> Result<(), OpError> {
    let path = workspace.read(|workspace, _| keymap_file(workspace.data_dir()))?;
    let (keymap, error) = match read_keymap_file(&path) {
        Ok(Some(keymap)) => (keymap, None),
        Ok(None) => (Keymap::default(), None),
        Err(error) => (
            workspace.read(|workspace, _| workspace.keymap().clone())?,
            Some(error.to_string()),
        ),
    };
    let same = workspace.read(|workspace, _| {
        *workspace.keymap() == keymap && workspace.keymap_error() == error.as_deref()
    })?;
    if same {
        return Ok(());
    }
    workspace.set_keymap(keymap, error)
}
