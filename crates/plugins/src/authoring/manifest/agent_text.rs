use std::path::Path;

use sha2::{Digest as _, Sha256};

use super::{Error, Manifest};

pub(super) fn hash(manifest: &Manifest, root: &Path) -> Result<Option<String>, Error> {
    if manifest.instructions.is_none()
        && manifest.skills.is_empty()
        && manifest.tools.is_empty()
        && manifest.cli.is_empty()
    {
        return Ok(None);
    }
    let mut hash = Sha256::new();
    if let Some(text) = &manifest.instructions {
        hash.update(b"instructions\0");
        hash.update(text.as_bytes());
    }
    for skill in &manifest.skills {
        let path = dunce::canonicalize(root.join(skill))?;
        hash.update(b"skill\0");
        hash.update(skill.to_string_lossy().as_bytes());
        hash.update(b"\0");
        hash.update(kg_core::hash_tree(&path)?.as_bytes());
        hash.update(b"\0");
    }
    for tool in &manifest.tools {
        hash.update(b"tool\0");
        hash.update(tool.name.as_bytes());
        hash.update(b"\0");
        hash.update(serde_json::to_string(&tool.scope)?.as_bytes());
        hash.update(b"\0");
        hash.update(tool.description.as_bytes());
        hash.update(b"\0");
        let text = std::fs::read_to_string(root.join(&tool.input))?;
        let mut schema: serde_json::Value = serde_json::from_str(&text)?;
        schema.sort_all_objects();
        hash.update(serde_json::to_string(&schema)?.as_bytes());
        hash.update(b"\0");
    }
    for group in &manifest.cli {
        hash.update(b"cli\0");
        hash.update(group.name.as_bytes());
        hash.update(b"\0");
        for command in &group.commands {
            hash.update(command.name.as_bytes());
            hash.update(b"\0");
            if let Some(usage) = &command.usage {
                hash.update(b"usage\0");
                hash.update(usage.as_bytes());
            }
            hash.update(b"\0");
        }
    }
    Ok(Some(kg_domain::hex::encode(&hash.finalize())))
}
