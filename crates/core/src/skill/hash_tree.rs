use std::path::Path;

/// Hashes the names and contents of every file and folder under `root`.
///
/// # Errors
/// When a folder or a file under `root` cannot be read.
pub fn hash_tree(root: &Path) -> std::io::Result<String> {
    use sha2::{Digest as _, Sha256};
    fn visit(dir: &Path, root: &Path, hash: &mut Sha256) -> std::io::Result<()> {
        let mut entries = std::fs::read_dir(dir)?.collect::<std::io::Result<Vec<_>>>()?;
        entries.sort_by_key(std::fs::DirEntry::file_name);
        for entry in entries {
            let path = entry.path();
            let relative = path.strip_prefix(root).unwrap_or(&path);
            if path.is_dir() {
                hash.update(b"dir\0");
                hash.update(relative.to_string_lossy().as_bytes());
                hash.update(b"\0");
                visit(&path, root, hash)?;
            } else {
                hash.update(b"file\0");
                hash.update(relative.to_string_lossy().as_bytes());
                hash.update(b"\0");
                hash.update(std::fs::read(&path)?);
            }
        }
        Ok(())
    }
    let mut hash = Sha256::new();
    visit(root, root, &mut hash)?;
    Ok(kg_domain::hex::encode(&hash.finalize()))
}
