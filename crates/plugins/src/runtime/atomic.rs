use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use cap_std::fs::{Dir, OpenOptions};

pub(crate) enum AtomicStage {
    Create,
    Rename,
}

pub(crate) fn write_atomic<T, E>(
    dir: &Dir,
    target: &Path,
    write: impl FnOnce(&mut cap_std::fs::File) -> Result<T, E>,
    failed: impl Fn(AtomicStage, std::io::Error) -> E,
) -> Result<T, E> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let parent = target.parent().unwrap_or_else(|| Path::new(""));
    let name = target
        .file_name()
        .map_or_else(|| "tmp".into(), |name| name.to_string_lossy().into_owned());
    let temp = parent.join(format!(
        ".{name}.tmp-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = dir.remove_file(&temp);
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    let mut file = dir
        .open_with(&temp, &options)
        .map_err(|error| failed(AtomicStage::Create, error))?;
    let outcome = match write(&mut file) {
        Ok(outcome) => outcome,
        Err(error) => {
            drop(file);
            let _ = dir.remove_file(&temp);
            return Err(error);
        }
    };
    drop(file);
    if let Err(error) = dir.rename(&temp, dir, target) {
        let _ = dir.remove_file(&temp);
        return Err(failed(AtomicStage::Rename, error));
    }
    Ok(outcome)
}
