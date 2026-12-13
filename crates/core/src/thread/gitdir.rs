use std::path::{Path, PathBuf};

pub(crate) fn linked_git_common_dir(folder: &Path) -> Option<PathBuf> {
    let dotgit = folder.join(".git");
    if dotgit.is_dir() {
        return None;
    }
    let text = std::fs::read_to_string(&dotgit).ok()?;
    let gitdir = text
        .lines()
        .find_map(|line| line.strip_prefix("gitdir:").map(str::trim))?;
    if gitdir.is_empty() {
        return None;
    }
    let dir = Path::new(gitdir);
    let dir = if dir.is_absolute() {
        dir.to_path_buf()
    } else {
        folder.join(dir)
    };
    let common = std::fs::read_to_string(dir.join("commondir"))
        .ok()
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
        .map(|text| {
            let path = Path::new(&text);
            if path.is_absolute() {
                path.to_path_buf()
            } else {
                dir.join(path)
            }
        })
        .unwrap_or(dir);
    Some(dunce::canonicalize(&common).unwrap_or(common))
}
