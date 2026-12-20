use std::path::{Path, PathBuf};

use kg_domain::{OpError, Plugin, prefs};
use kg_store::Store;

use crate::host::database::Result;
use crate::workspace::clock::closed;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PreviewMode {
    Off,
    Headless,
    Interactive,
}

pub(crate) fn preview_mode(setting: Option<&serde_json::Value>) -> PreviewMode {
    match setting {
        None => PreviewMode::Off,
        Some(value)
            if value
                .get("interactiveApprovals")
                .and_then(serde_json::Value::as_bool)
                == Some(true) =>
        {
            PreviewMode::Interactive
        }
        Some(_) => PreviewMode::Headless,
    }
}

fn ensure_personal(data_dir: &Path, store: &Store) -> Result<()> {
    let personal = data_dir.join("personal");
    std::fs::create_dir_all(&personal)
        .map_err(|error| OpError::Failed(format!("{}: {error}", personal.display())))?;
    if store
        .project(&kg_domain::ProjectId::personal())
        .map_err(closed)?
        .is_none()
    {
        store
            .put_project(&kg_domain::Project {
                id: kg_domain::ProjectId::personal(),
                kind: kg_domain::ProjectKind::Personal,
                name: "Personal".into(),
                path: dunce::canonicalize(&personal)
                    .map_err(|error| OpError::Failed(format!("{}: {error}", personal.display())))?,
                git_remote_url: None,
                sort: 0,
                program: None,
            })
            .map_err(closed)?;
    }
    Ok(())
}

fn seed_preview_setting(data_dir: &Path, plugin: &Plugin, value: &serde_json::Value) -> Result<()> {
    let (store, _) = open_data(data_dir)?;
    store.insert_plugin(plugin).map_err(closed)?;
    store.set_setting(prefs::PREVIEW, value).map_err(closed)
}

/// # Errors
/// Fails when the folder or database cannot be opened or written.
pub fn seed_preview(data_dir: &Path, plugin: &Plugin) -> Result<()> {
    seed_preview_setting(data_dir, plugin, &serde_json::Value::Bool(true))
}

/// # Errors
/// Fails when the folder or database cannot be opened or written.
pub fn seed_preview_interactive(data_dir: &Path, plugin: &Plugin) -> Result<()> {
    seed_preview_setting(
        data_dir,
        plugin,
        &serde_json::json!({ "interactiveApprovals": true }),
    )
}

pub(crate) fn open_data(data_dir: &Path) -> Result<(Store, PathBuf)> {
    std::fs::create_dir_all(data_dir)
        .map_err(|error| OpError::Failed(format!("{}: {error}", data_dir.display())))?;
    let data_dir = dunce::canonicalize(data_dir)
        .map_err(|error| OpError::Failed(format!("{}: {error}", data_dir.display())))?;
    let database = data_dir.join("kagan.sqlite3");
    let store = Store::open(&database)
        .map_err(|error| OpError::Failed(format!("{}: {error}", database.display())))?;
    ensure_personal(&data_dir, &store)?;
    Ok((store, data_dir))
}

#[cfg(test)]
#[path = "data_test.rs"]
mod tests;
