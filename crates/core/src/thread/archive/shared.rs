use gpui::{AsyncApp, WeakEntity};
use kg_domain::{Event, ProjectId, ThreadId};

use crate::host::database::Result;
use crate::thread::interaction::take_thread_replies;
use crate::workspace::clock::closed;
use crate::workspace::core::Workspace;

const NAMED: usize = 3;

pub(crate) fn refused(store: &kg_store::Store, root: &ThreadId) -> kg_store::Result<bool> {
    for id in store.owned_threads(root)? {
        if let Some(environment_id) = store.thread(&id)?.and_then(|thread| thread.environment_id)
            && store
                .environment(&environment_id)?
                .is_some_and(|environment| environment.error.is_some())
        {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(crate) fn forget(
    this: &WeakEntity<Workspace>,
    deleted: Vec<(Event, ProjectId)>,
    cx: &mut AsyncApp,
) -> Result<Vec<ThreadId>> {
    let ids: Vec<ThreadId> = deleted
        .iter()
        .map(|(event, _)| event.thread_id.clone())
        .collect();
    let data_dir = this
        .update(cx, |workspace, _| workspace.data_dir().to_path_buf())
        .map_err(closed)?;
    // A thread's copies go with the thread the person approved deleting; a copy that cannot be
    // removed must not fail a delete that has already happened.
    for id in &ids {
        _ = std::fs::remove_dir_all(data_dir.join("attachments").join(&id.0));
    }
    this.update(cx, |workspace, cx| forget_deleted(workspace, deleted, cx))
        .map_err(closed)?;
    Ok(ids)
}

// Whether there is room to rewrite the file, which needs about its own size in free disk.
pub(crate) fn room_to_vacuum(file: u64, free: Option<u64>) -> bool {
    free.is_none_or(|free| free >= file)
}

// Up to `NAMED` titles in quotes, then the rest as one more item of the same list:
// "“A”, “B”, “C” and 2 more archived threads", so no second "and" starts a new sentence.
pub(crate) fn names(titles: &[String]) -> String {
    let quoted: Vec<String> = titles
        .iter()
        .take(NAMED)
        .map(|title| format!("“{title}”"))
        .collect();
    let rest = titles.len().saturating_sub(quoted.len());
    if rest > 0 {
        let threads = if rest == 1 { "thread" } else { "threads" };
        return format!("{} and {rest} more archived {threads}", quoted.join(", "));
    }
    match quoted.split_last() {
        None => String::new(),
        Some((last, [])) => last.clone(),
        Some((last, first)) => format!("{} and {last}", first.join(", ")),
    }
}

// Forgets the deleted threads in the window: their attachments, their rows, their runs and their
// files, in the one place both deletes use.
pub(crate) fn forget_deleted(
    workspace: &mut Workspace,
    deleted: Vec<(kg_domain::Event, kg_domain::ProjectId)>,
    cx: &mut gpui::Context<Workspace>,
) {
    workspace.touch();
    for (event, project_id) in deleted {
        take_thread_replies(workspace, &event.thread_id);
        crate::thread::terminal::kill(workspace, &event.thread_id);
        workspace.threads.remove(&event.thread_id);
        workspace.tasks.remove(&event.thread_id);
        cx.emit(crate::workspace::core::WorkspaceEvent::Event {
            event: Box::new(event),
            project_id,
        });
    }
    cx.notify();
}
