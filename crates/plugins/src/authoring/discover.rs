use std::collections::BTreeMap;
use std::path::Path;

use kg_domain::{OpError, ThemeFile};
use serde_json::Value;

use crate::Result;
use crate::manifest::{self, Manifest};

pub(crate) struct Discovered {
    pub(crate) manifest: Manifest,
    pub(crate) schemas: Vec<Schema>,
    pub(crate) icon: Vec<u8>,
    pub(crate) icons: BTreeMap<String, Vec<u8>>,
    pub(crate) themes: Vec<(String, ThemeFile)>,
}

pub(crate) struct Schema {
    pub(crate) value: Value,
    pub(crate) validator: crate::schema::Validator,
}

pub(crate) fn discover(root: &Path, data_dir: &Path) -> Result<Discovered> {
    let manifest = manifest::read(root, data_dir)?;
    let icon = manifest
        .icon
        .as_ref()
        .and_then(|path| {
            let root = dunce::canonicalize(root).ok()?;
            let path = dunce::canonicalize(root.join(path)).ok()?;
            path.starts_with(&root)
                .then_some(path)
                .and_then(|path| std::fs::read(path).ok())
        })
        .unwrap_or_default();
    let icons = crate::icon::assets(root, &manifest).map_err(|error| {
        OpError::Invalid(format!("{} in {}: {error}", manifest::FILE, root.display()))
    })?;
    let schemas = manifest
        .tools
        .iter()
        .map(|tool| {
            let invalid = |message: String| {
                OpError::Invalid(format!(
                    "plugin {} tool {} input {}: {message}",
                    manifest.id,
                    tool.name,
                    tool.input.display()
                ))
            };
            let text = std::fs::read_to_string(root.join(&tool.input))
                .map_err(|error| invalid(error.to_string()))?;
            let value: Value =
                serde_json::from_str(&text).map_err(|error| invalid(error.to_string()))?;
            if value["type"] != "object" {
                return Err(invalid("the schema must have type object".into()));
            }
            let validator = crate::schema::Validator::compile(&value).map_err(invalid)?;
            Ok(Schema { value, validator })
        })
        .collect::<Result<_>>()?;
    let themes = manifest.themes(root).map_err(|message| {
        OpError::Invalid(format!(
            "{} in {}: {message}",
            manifest::FILE,
            root.display()
        ))
    })?;
    Ok(Discovered {
        manifest,
        schemas,
        icon,
        icons,
        themes,
    })
}
