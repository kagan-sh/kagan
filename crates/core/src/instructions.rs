use std::io::Read as _;
use std::path::{Path, PathBuf};

use gpui::{AsyncApp, WeakEntity};
use kg_domain::{INSTRUCTIONS_MAX, InstructionsOp, OpError, OpResult, ProjectId};

use crate::workspace::core::Workspace;
use crate::workspace::{clock::closed, clock::missing};

const GLOBAL_HEADING: &str = "Instructions from your kagan instructions file:";
const PROJECT_HEADING: &str = "Instructions from this project's kagan instructions file:";

pub(crate) async fn run(
    this: &WeakEntity<Workspace>,
    op: InstructionsOp,
    cx: &mut AsyncApp,
) -> Result<OpResult, OpError> {
    let project = match &op {
        InstructionsOp::Get { project }
        | InstructionsOp::Set { project, .. }
        | InstructionsOp::Clear { project, .. } => project.clone(),
    };
    let path = file_for(this, project.as_ref(), cx)?;
    let runtime = crate::workspace::clock::runtime(this, cx)?;
    match op {
        InstructionsOp::Get { .. } => {
            let text = runtime.spawn_blocking(move || read_text(&path)).await?;
            Ok(OpResult::Text(text))
        }
        InstructionsOp::Set { text, expected, .. } => {
            let Some(text) = text else {
                return Err(OpError::Invalid("give the rules text, or --file".into()));
            };
            if text.len() > INSTRUCTIONS_MAX {
                return Err(OpError::Invalid(format!(
                    "the rules are {} bytes; the limit is {INSTRUCTIONS_MAX} bytes",
                    text.len()
                )));
            }
            runtime
                .spawn_blocking(move || {
                    unchanged(&path, expected.as_deref())?;
                    write(&path, &text)
                })
                .await?;
            crate::workspace::clock::changed(this, cx)?;
            Ok(OpResult::Done)
        }
        InstructionsOp::Clear { expected, .. } => {
            runtime
                .spawn_blocking(move || {
                    unchanged(&path, expected.as_deref())?;
                    remove(&path)
                })
                .await?;
            crate::workspace::clock::changed(this, cx)?;
            Ok(OpResult::Done)
        }
    }
}

/// The rules a thread's program is told when it starts in `project_id`: the global rules, then
/// the project's, each cut at the cap.
pub(crate) async fn for_thread(
    this: &WeakEntity<Workspace>,
    project_id: &ProjectId,
    cx: &mut AsyncApp,
) -> Result<String, OpError> {
    let (global, project) = this
        .update(cx, |workspace, cx| {
            let folder = workspace
                .projects
                .get(project_id)
                .map(|project| project.read(cx).record.path.clone());
            (
                global_file(&workspace.data_dir),
                folder.map(|folder| project_file(&folder)),
            )
        })
        .map_err(closed)?;
    let runtime = crate::workspace::clock::runtime(this, cx)?;
    Ok(runtime
        .spawn_blocking(move || {
            let project = project.map_or_default(|path| read_for_start(&path));
            compose(&read_for_start(&global), &project)
        })
        .await)
}

fn file_for(
    this: &WeakEntity<Workspace>,
    project: Option<&ProjectId>,
    cx: &mut AsyncApp,
) -> Result<PathBuf, OpError> {
    this.update(cx, |workspace, cx| match project {
        None => Ok(global_file(&workspace.data_dir)),
        Some(id) => workspace
            .projects
            .get(id)
            .map(|project| project_file(&project.read(cx).record.path))
            .ok_or_else(|| missing("project", id)),
    })
    .map_err(closed)?
}

pub(crate) fn global_file(data_dir: &Path) -> PathBuf {
    data_dir.join("instructions.md")
}

fn project_file(folder: &Path) -> PathBuf {
    folder.join(".kagan").join("instructions.md")
}

const READ_MAX: u64 = 1024 * 1024;

fn read_for_start(path: &Path) -> String {
    let Ok(file) = std::fs::File::open(path) else {
        return String::new();
    };
    let mut bytes = Vec::new();
    _ = file
        .take(INSTRUCTIONS_MAX as u64 + 3)
        .read_to_end(&mut bytes);
    String::from_utf8_lossy(&bytes).into_owned()
}

fn read_text(path: &Path) -> Result<String, OpError> {
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(String::new()),
        Err(error) => return Err(error.into()),
    };
    let mut bytes = Vec::new();
    file.take(READ_MAX).read_to_end(&mut bytes)?;
    let truncated = bytes.len() as u64 == READ_MAX;
    match String::from_utf8(bytes) {
        Ok(text) => Ok(text),
        Err(error) => {
            let cut_inside_a_character = truncated && error.utf8_error().error_len().is_none();
            if cut_inside_a_character {
                let valid = error.utf8_error().valid_up_to();
                let bytes = error.into_bytes();
                return Ok(String::from_utf8_lossy(&bytes[..valid]).into_owned());
            }
            Err(OpError::Invalid("the rules file is not UTF-8".into()))
        }
    }
}

fn write(path: &Path, text: &str) -> Result<(), OpError> {
    let Some(dir) = path.parent() else {
        return Err(OpError::Failed(format!("{} has no folder", path.display())));
    };
    match std::fs::create_dir(dir) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(OpError::Invalid(
                "the folder for these rules is missing".into(),
            ));
        }
        Err(error) => return Err(error.into()),
    }
    Ok(crate::host::disk::write_atomic(path, text)?)
}

fn unchanged(path: &Path, expected: Option<&str>) -> Result<(), OpError> {
    match expected {
        Some(expected) if read_text(path)? != expected => Err(OpError::Changed(
            "the rules changed since they were read".into(),
        )),
        _ => Ok(()),
    }
}

fn remove(path: &Path) -> Result<(), OpError> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

fn compose(global: &str, project: &str) -> String {
    [(GLOBAL_HEADING, global), (PROJECT_HEADING, project)]
        .into_iter()
        .filter_map(|(heading, text)| {
            let text = cut(text).trim();
            (!text.is_empty()).then(|| format!("{heading}\n{text}"))
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn cut(text: &str) -> &str {
    if text.len() <= INSTRUCTIONS_MAX {
        return text;
    }
    let mut end = INSTRUCTIONS_MAX;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compose_keeps_global_then_project_under_their_own_headings() {
        let text = compose("  be brief  \n", "use cargo t\n");
        assert_eq!(
            text,
            format!("{GLOBAL_HEADING}\nbe brief\n\n{PROJECT_HEADING}\nuse cargo t")
        );
    }

    #[test]
    fn compose_adds_nothing_for_blank_files() {
        assert_eq!(compose("", " \n"), "");
    }

    #[test]
    fn compose_cuts_each_file_at_the_cap_on_a_character_boundary() {
        let global = format!("{}é", "a".repeat(INSTRUCTIONS_MAX - 1));
        let project = "b".repeat(INSTRUCTIONS_MAX + 10);
        let text = compose(&global, &project);
        let global_part = format!("{GLOBAL_HEADING}\n{}", "a".repeat(INSTRUCTIONS_MAX - 1));
        assert!(text.starts_with(&global_part), "{text}");
        assert!(!text.contains('é'), "a split character was kept");
        assert!(text.contains(&"b".repeat(INSTRUCTIONS_MAX)));
        assert!(!text.contains(&"b".repeat(INSTRUCTIONS_MAX + 1)));
    }
}
