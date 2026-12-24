use gpui::{AsyncApp, Entity, WeakEntity};
use kg_domain::{OpError, ThreadId};

use crate::host::database::Result;
use crate::workspace::clock::{closed, missing};
use crate::workspace::core::Workspace;
use crate::workspace::entity::Thread;

pub(crate) fn clean_title(title: &str) -> Result<String> {
    let title: String = title
        .chars()
        .filter(|ch| !kg_domain::unsafe_char(*ch))
        .collect();
    let title = title.trim();
    if title.is_empty() {
        return Err(OpError::Invalid("a thread needs a title".into()));
    }
    if title.chars().count() > kg_domain::TITLE_MAX {
        return Err(OpError::Invalid(format!(
            "a thread title is longer than {} characters",
            kg_domain::TITLE_MAX
        )));
    }
    Ok(title.to_owned())
}

pub(crate) fn link(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    cx: &mut AsyncApp,
) -> Result<kg_domain::Link> {
    Ok(thread(this, id, cx)?.read_with(cx, |thread, _| thread.record.link))
}

pub(crate) fn thread(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    cx: &mut AsyncApp,
) -> Result<Entity<Thread>> {
    this.update(cx, |workspace, _| workspace.threads.get(id).cloned())
        .map_err(closed)?
        .ok_or_else(|| missing("thread", id))
}

pub(crate) fn child_notice(title: &str, error: Option<&str>, before_turn: bool) -> String {
    let because = error.map_or_default(|error| format!(": {error}"));
    if before_turn {
        format!("Child thread \"{title}\" failed before its first turn{because}.")
    } else {
        format!("Child thread \"{title}\" failed{because}.")
    }
}

pub(crate) fn thread_folder(
    this: &WeakEntity<Workspace>,
    thread: &Entity<Thread>,
    cx: &mut AsyncApp,
) -> Result<std::path::PathBuf> {
    let environment = thread.read_with(cx, |thread, _| thread.record.environment_id.clone());
    this.update(cx, |workspace, cx| {
        environment
            .as_ref()
            .and_then(|id| workspace.environments.get(id))
            .map(|environment| environment.read(cx).record.path.clone())
    })
    .map_err(closed)?
    .ok_or_else(|| OpError::Invalid("the thread has no folder".into()))
}
