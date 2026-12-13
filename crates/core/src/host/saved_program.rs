use std::io::Read as _;
use std::path::{Path, PathBuf};

use gpui_kit::AsyncApp;
use kg_domain::{OpError, OpResult, SAVED_ICON_MAX_BYTES, SavedProgram, saved_name, split_program};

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
    let name = saved_name(&name).map_err(OpError::Invalid)?;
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
    let to = saved_name(&to).map_err(OpError::Invalid)?;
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
    if path.as_os_str().is_empty() || !path.is_absolute() {
        return Err(OpError::Invalid("icon path must be absolute".into()));
    }
    let canonical =
        dunce::canonicalize(path).map_err(|_| OpError::Invalid("icon file is missing".into()))?;
    if !canonical.is_file() {
        return Err(OpError::Invalid("icon file is missing".into()));
    }
    let svg = canonical
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("svg"));
    if !svg {
        return Err(OpError::Invalid("icon must be an .svg file".into()));
    }
    let bytes = read_icon_bytes(&canonical)?;
    let _ = bytes;
    Ok(canonical)
}

pub(crate) fn read_validated_icon(path: &Path) -> Result<(PathBuf, Vec<u8>)> {
    if path.as_os_str().is_empty() || !path.is_absolute() {
        return Err(OpError::Invalid("icon path must be absolute".into()));
    }
    let canonical =
        dunce::canonicalize(path).map_err(|_| OpError::Invalid("icon file is missing".into()))?;
    if !canonical.is_file() {
        return Err(OpError::Invalid("icon file is missing".into()));
    }
    if !canonical
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("svg"))
    {
        return Err(OpError::Invalid("icon must be an .svg file".into()));
    }
    read_icon_bytes(&canonical).map(|bytes| (canonical, bytes))
}

fn read_icon_bytes(canonical: &Path) -> Result<Vec<u8>> {
    let file = std::fs::File::open(canonical)
        .map_err(|_| OpError::Invalid("icon file is missing".into()))?;
    let mut take = file.take((SAVED_ICON_MAX_BYTES + 1) as u64);
    let mut bytes = Vec::new();
    take.read_to_end(&mut bytes)
        .map_err(|_| OpError::Invalid("icon file is missing".into()))?;
    if bytes.is_empty() || bytes.len() > SAVED_ICON_MAX_BYTES {
        return Err(OpError::Invalid("icon is larger than 64 KiB".into()));
    }
    let text = std::str::from_utf8(&bytes)
        .map_err(|_| OpError::Invalid("icon is not valid SVG".into()))?;
    check_svg(text)?;
    Ok(bytes)
}

fn check_svg(text: &str) -> Result<()> {
    let mut rest = text.trim_start();
    loop {
        let lower = rest.to_ascii_lowercase();
        if lower.starts_with("<?xml") {
            let Some(end) = rest.find("?>") else {
                return Err(OpError::Invalid("icon is not valid SVG".into()));
            };
            rest = rest[end + 2..].trim_start();
        } else if rest.starts_with("<!--") {
            let Some(end) = rest.find("-->") else {
                return Err(OpError::Invalid("icon is not valid SVG".into()));
            };
            rest = rest[end + 3..].trim_start();
        } else {
            break;
        }
    }
    let lower = rest.to_ascii_lowercase();
    if !lower.starts_with("<svg") || !lower.contains("</svg>") {
        return Err(OpError::Invalid("icon is not valid SVG".into()));
    }
    if lower.contains("<script")
        || lower.contains("<foreignobject")
        || lower.contains("javascript:")
        || lower.contains("data:text/html")
        || has_inline_handler(&lower)
    {
        return Err(OpError::Invalid("icon is not safe SVG".into()));
    }
    Ok(())
}

fn has_inline_handler(lower: &str) -> bool {
    let bytes = lower.as_bytes();
    let mut i = 0;
    while i + 2 < bytes.len() {
        let boundary = bytes[i] == b'<'
            || bytes[i] == b'/'
            || bytes[i].is_ascii_whitespace()
            || bytes[i] == b'"'
            || bytes[i] == b'\'';
        if boundary && bytes[i + 1] == b'o' && bytes[i + 2] == b'n' {
            let mut j = i + 3;
            let start = j;
            while j < bytes.len() && bytes[j].is_ascii_lowercase() {
                j += 1;
            }
            if j > start {
                while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j < bytes.len() && bytes[j] == b'=' {
                    return true;
                }
            }
        }
        i += 1;
    }
    false
}
