use std::collections::BTreeMap;
use std::hash::{Hash as _, Hasher as _};
use std::path::{Path, PathBuf};

use kg_domain::OpError;

pub(crate) fn hashes(root: &Path) -> Result<BTreeMap<PathBuf, u64>, OpError> {
    fn visit(folder: &Path, files: &mut BTreeMap<PathBuf, u64>) -> Result<(), OpError> {
        let entries = match std::fs::read_dir(folder) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error.into()),
        };
        for entry in entries {
            let entry = entry?;
            let kind = entry.file_type()?;
            if kind.is_dir() {
                if !matches!(entry.file_name().to_str(), Some(".git" | "node_modules")) {
                    visit(&entry.path(), files)?;
                }
            } else if kind.is_file() {
                let mut hash = std::collections::hash_map::DefaultHasher::new();
                let bytes = match std::fs::read(entry.path()) {
                    Ok(bytes) => bytes,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                    Err(error) => return Err(error.into()),
                };
                bytes.hash(&mut hash);
                files.insert(entry.path(), hash.finish());
            }
        }
        Ok(())
    }
    let mut files = BTreeMap::new();
    visit(root, &mut files)?;
    Ok(files)
}
