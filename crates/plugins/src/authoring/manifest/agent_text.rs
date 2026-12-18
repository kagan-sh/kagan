use std::path::{Path, PathBuf};

use sha2::{Digest as _, Sha256};

use super::Error;

pub(super) fn hash(
    instructions: Option<&str>,
    skills: &[PathBuf],
    root: &Path,
) -> Result<Option<String>, Error> {
    if instructions.is_none() && skills.is_empty() {
        return Ok(None);
    }
    let mut hash = Sha256::new();
    if let Some(text) = instructions {
        hash.update(b"instructions\0");
        hash.update(text.as_bytes());
    }
    for skill in skills {
        let path = dunce::canonicalize(root.join(skill))?;
        hash.update(b"skill\0");
        hash.update(skill.to_string_lossy().as_bytes());
        hash.update(b"\0");
        hash.update(kg_core::hash_tree(&path)?.as_bytes());
        hash.update(b"\0");
    }
    Ok(Some(kg_domain::hex::encode(&hash.finalize())))
}
