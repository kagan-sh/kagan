use std::path::{Path, PathBuf};

use gpui::AsyncApp;
use kg_domain::{OpError, OpResult, SavedProgram, saved_name, split_program};

use crate::Requester;
use crate::host::database::{Database, Result};
use crate::workspace::missing;

// Each change is one database call, so a name is never taken twice and a rename is all or nothing.

pub(crate) async fn save(
    database: Database,
    name: String,
    line: String,
    acp: bool,
    icon: Option<PathBuf>,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let name = saved_name(&name).map_err(|error| OpError::Invalid(error.to_string()))?;
    let trimmed = line.trim().to_owned();
    split_program(&trimmed).map_err(|error| OpError::Invalid(error.to_string()))?;
    let icon = match icon {
        Some(path) => {
            let validated = cx
                .background_executor()
                .spawn(async move { validate_icon(&path) })
                .await;
            Some(validated?)
        }
        None => None,
    };
    let program = SavedProgram {
        name,
        line: trimmed,
        pinned: false,
        acp,
        icon,
    };
    database
        .call(move |store| store.upsert_saved_program(&program))
        .await?;
    Ok(OpResult::Done)
}

enum Renamed {
    Missing(String),
    Taken,
    Done,
}

pub(crate) async fn rename(database: Database, name: String, to: String) -> Result<OpResult> {
    let to = saved_name(&to).map_err(|error| OpError::Invalid(error.to_string()))?;
    let from = name.trim().to_owned();
    let target = to.clone();
    // The same name in another case is this program, so renaming to it only changes the case.
    let outcome = database
        .call(move |store| {
            if store.saved_program(&from)?.is_none() {
                return Ok(Renamed::Missing(from));
            }
            if !target.eq_ignore_ascii_case(&from) && store.saved_program(&target)?.is_some() {
                return Ok(Renamed::Taken);
            }
            store.rename_saved_program(&from, &target)?;
            Ok(Renamed::Done)
        })
        .await?;
    match outcome {
        Renamed::Missing(from) => Err(missing("saved program", &from)),
        Renamed::Taken => Err(OpError::Invalid(format!(
            "a saved program named {to} already exists"
        ))),
        Renamed::Done => Ok(OpResult::Done),
    }
}

// A name that is not saved is refused before anyone is asked; the person approves the delete in the app.
pub(crate) async fn remove(
    database: Database,
    requester: Option<Requester>,
    name: String,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let name = name.trim().to_owned();
    let lookup = name.clone();
    if database
        .call(move |store| store.saved_program(&lookup))
        .await?
        .is_none()
    {
        return Err(missing("saved program", &name));
    }
    crate::workspace::approve(
        None,
        requester,
        format!("Delete the saved program “{name}”?"),
        "Delete",
        cx,
    )
    .await?;
    database
        .call(move |store| store.delete_saved_program(&name))
        .await?;
    Ok(OpResult::Done)
}

pub(crate) async fn pin(database: Database, name: String, pinned: bool) -> Result<OpResult> {
    let name = name.trim().to_owned();
    database
        .call(move |store| store.set_saved_program_pinned(&name, pinned))
        .await?;
    Ok(OpResult::Done)
}

pub(crate) fn validate_icon(path: &Path) -> Result<PathBuf> {
    read_validated_icon(path).map(|(canonical, _)| canonical)
}

pub(crate) fn read_validated_icon(path: &Path) -> Result<(PathBuf, Vec<u8>)> {
    if path.as_os_str().is_empty() || !path.is_absolute() {
        return Err(OpError::Invalid("icon path must be absolute".into()));
    }
    let canonical =
        dunce::canonicalize(path).map_err(|_| OpError::Invalid("icon file is missing".into()))?;
    let bytes =
        kg_domain::svg::load(&canonical).map_err(|error| OpError::Invalid(error.to_string()))?;
    Ok((canonical, bytes))
}
