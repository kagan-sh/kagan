use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};

use kg_domain::OpError;
use serde::Deserialize;

use crate::Result;
use crate::manifest::inside;

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct Index<E> {
    #[serde(rename = "$schema")]
    _schema: Option<String>,
    pub(crate) schema_version: u32,
    pub(crate) name: String,
    pub(crate) plugins: Vec<E>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    name: String,
    source: PathBuf,
}

fn same_relative(selected: &Path, source: &Path) -> bool {
    fn parts(path: &Path) -> Option<Vec<&OsStr>> {
        let mut parts = Vec::new();
        for component in path.components() {
            match component {
                Component::CurDir => {}
                Component::Normal(part) => parts.push(part),
                Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
            }
        }
        Some(parts)
    }
    match (parts(selected), parts(source)) {
        (Some(selected), Some(source)) => selected == source,
        _ => false,
    }
}

pub(super) fn select(root: &Path, selected: Option<&Path>) -> Result<PathBuf> {
    let path = root.join(".kagan/plugins.json");
    let folder = match std::fs::read_to_string(&path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            selected.unwrap_or(Path::new(".")).to_owned()
        }
        Err(error) => return Err(error.into()),
        Ok(text) => {
            let index: Index<Entry> = serde_json::from_str(&text)
                .map_err(|error| OpError::Invalid(format!("{}: {error}", path.display())))?;
            if index.schema_version != 1 || index.name.trim().is_empty() || index.plugins.is_empty()
            {
                return Err(OpError::Invalid(format!(
                    "{} needs schemaVersion 1, a name and plugins",
                    path.display()
                )));
            }
            let mut names = std::collections::BTreeSet::new();
            for entry in &index.plugins {
                if entry.name.trim().is_empty()
                    || !names.insert(&entry.name)
                    || inside(root, &entry.source).is_none()
                {
                    return Err(OpError::Invalid(format!(
                        "{} has invalid or repeated plugin {}",
                        path.display(),
                        entry.name
                    )));
                }
            }
            let entry = match selected {
                Some(selected) => index.plugins.iter().find(|entry| {
                    selected == Path::new(&entry.name) || same_relative(selected, &entry.source)
                }),
                None if index.plugins.len() == 1 => index.plugins.first(),
                None => None,
            }
            .ok_or_else(|| {
                OpError::Invalid(format!(
                    "{}: choose --plugin {}",
                    path.display(),
                    index
                        .plugins
                        .iter()
                        .map(|entry| entry.name.as_str())
                        .collect::<Vec<_>>()
                        .join(" | ")
                ))
            })?;
            entry.source.clone()
        }
    };
    let joined = inside(root, &folder).ok_or_else(|| {
        OpError::Invalid("plugin source must be a folder inside the repository".into())
    })?;
    let canonical = dunce::canonicalize(&joined)?;
    let root = dunce::canonicalize(root)?;
    if !canonical.starts_with(&root) {
        return Err(OpError::Invalid(
            "plugin source escapes the repository".into(),
        ));
    }
    canonical
        .strip_prefix(root)
        .map(Path::to_path_buf)
        .map_err(|error| OpError::Invalid(error.to_string()))
}
