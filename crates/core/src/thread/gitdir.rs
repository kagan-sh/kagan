use std::path::{Path, PathBuf};

pub(crate) fn linked_git_common_dir(folder: &Path) -> Option<PathBuf> {
    let dotgit = folder.join(".git");
    if dotgit.is_dir() {
        return None;
    }
    if !std::fs::symlink_metadata(&dotgit).is_ok_and(|meta| meta.file_type().is_file()) {
        return None;
    }
    let text = std::fs::read_to_string(&dotgit).ok()?;
    let gitdir = text
        .lines()
        .find_map(|line| line.strip_prefix("gitdir:").map(str::trim))?;
    if gitdir.is_empty() {
        return None;
    }
    let path = Path::new(gitdir);
    let dir = if path.is_absolute() {
        path.to_path_buf()
    } else {
        folder.join(path)
    };
    if !dir.join("HEAD").is_file() {
        return None;
    }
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
    let common = dunce::canonicalize(&common).ok()?;
    if !common.join("HEAD").is_file() {
        return None;
    }
    if !common.join("objects").is_dir() {
        return None;
    }
    if !common.join("refs").is_dir() {
        return None;
    }
    Some(common)
}

pub(crate) fn back_reference(common: &Path, folder: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(common.join("worktrees")) else {
        return false;
    };
    let pointed = dunce::canonicalize(folder.join(".git")).ok();
    entries.flatten().any(|entry| {
        let Ok(text) = std::fs::read_to_string(entry.path().join("gitdir")) else {
            return false;
        };
        let back = Path::new(text.trim());
        let back = if back.is_absolute() {
            back.to_path_buf()
        } else {
            entry.path().join(back)
        };
        let back = dunce::canonicalize(back).ok();
        back.is_some() && back == pointed
    })
}
