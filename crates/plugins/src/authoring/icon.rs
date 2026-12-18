use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use super::manifest::Manifest;

const PATH_ERROR: &str = "the icon must be a relative .svg path inside the plugin";

pub(crate) fn confine(root: &Path, rel: &str) -> Result<PathBuf, String> {
    if rel.is_empty() || rel.contains('\0') || rel.contains('\\') {
        return Err(PATH_ERROR.to_owned());
    }
    let candidate = Path::new(rel);
    if candidate
        .components()
        .any(|part| !matches!(part, Component::Normal(_)))
        || !candidate
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("svg"))
    {
        return Err(PATH_ERROR.to_owned());
    }
    let root = dunce::canonicalize(root).map_err(|_| PATH_ERROR.to_owned())?;
    let mut current = root.clone();
    let mut parts = candidate.components().peekable();
    while let Some(part) = parts.next() {
        let Component::Normal(name) = part else {
            return Err(PATH_ERROR.to_owned());
        };
        current.push(name);
        let meta = std::fs::symlink_metadata(&current).map_err(|_| PATH_ERROR.to_owned())?;
        if meta.file_type().is_symlink() {
            return Err(PATH_ERROR.to_owned());
        }
        let last = parts.peek().is_none();
        if (last && !meta.is_file()) || (!last && !meta.is_dir()) {
            return Err(PATH_ERROR.to_owned());
        }
    }
    let joined = dunce::canonicalize(&current).map_err(|_| PATH_ERROR.to_owned())?;
    if joined == root || !joined.starts_with(&root) {
        return Err(PATH_ERROR.to_owned());
    }
    Ok(joined)
}

pub(crate) fn load(root: &Path, rel: &str) -> Result<Vec<u8>, String> {
    let path = confine(root, rel)
        .map_err(|_| format!("icon {rel:?} must be a relative .svg path inside the plugin"))?;
    kg_domain::svg::load(&path).map_err(|error| format!("icon {rel:?}: {error}"))
}

pub(crate) fn assets(
    root: &Path,
    manifest: &Manifest,
) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let rels = manifest
        .commands
        .iter()
        .filter_map(|command| command.icon.as_deref())
        .chain(
            manifest
                .ui
                .panels
                .iter()
                .filter_map(|panel| panel.icon.as_deref()),
        )
        .chain(
            manifest
                .ui
                .status
                .iter()
                .filter_map(|status| status.icon.as_deref()),
        );
    let mut icons = BTreeMap::new();
    for rel in rels {
        if icons.contains_key(rel) {
            continue;
        }
        icons.insert(rel.to_owned(), load(root, rel)?);
    }
    Ok(icons)
}
