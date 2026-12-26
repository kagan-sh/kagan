use std::collections::{BTreeSet, HashMap};

use kg_domain::{
    Environment, EnvironmentId, Event, OpError, OpResult, ProjectId, Thread, ThreadId, Timestamp,
};

use crate::environment;
use crate::host::database::{Database, Result};
use crate::workspace::{Hold, WorkspaceHandle};
use crate::{Requester, Workspace};

use super::interaction::{remove_interactions, take_thread_replies};

const NAMED: usize = 3;

mod purge;

pub(super) struct Tree<'a> {
    threads: HashMap<ThreadId, &'a Thread>,
    children: HashMap<ThreadId, Vec<ThreadId>>,
    environments: HashMap<EnvironmentId, &'a Environment>,
}

impl<'a> Tree<'a> {
    pub(super) fn new(threads: &'a [Thread], environments: &'a [Environment]) -> Self {
        let mut children: HashMap<ThreadId, Vec<ThreadId>> = HashMap::new();
        for thread in threads {
            if let Some(owner) = &thread.lifecycle_owner_thread_id {
                children
                    .entry(owner.clone())
                    .or_default()
                    .push(thread.id.clone());
            }
        }
        Self {
            threads: threads
                .iter()
                .map(|thread| (thread.id.clone(), thread))
                .collect(),
            children,
            environments: environments
                .iter()
                .map(|environment| (environment.id.clone(), environment))
                .collect(),
        }
    }

    pub(super) fn owned(&self, root: &ThreadId) -> Vec<ThreadId> {
        let mut seen = BTreeSet::new();
        let mut stack = vec![root.clone()];
        let mut owned = Vec::new();
        while let Some(id) = stack.pop() {
            if !self.threads.contains_key(&id) || !seen.insert(id.clone()) {
                continue;
            }
            owned.push(id.clone());
            if let Some(next) = self.children.get(&id) {
                stack.extend(next.iter().cloned());
            }
        }
        owned
    }

    pub(super) fn thread(&self, id: &ThreadId) -> Option<&'a Thread> {
        self.threads.get(id).copied()
    }

    pub(super) fn refused(&self, root: &ThreadId) -> bool {
        self.owned(root).into_iter().any(|id| {
            self.threads
                .get(&id)
                .and_then(|thread| thread.environment_id.as_ref())
                .and_then(|environment| self.environments.get(environment))
                .is_some_and(|environment| environment.error.is_some())
        })
    }
}

fn refused(store: &kg_store::Store, root: &ThreadId) -> kg_store::Result<bool> {
    let threads = store.all_threads()?;
    let environments = store.all_environments()?;
    Ok(Tree::new(&threads, &environments).refused(root))
}

pub(crate) use purge::sweep_archived;
pub(super) use purge::{delete_archived, delete_archived_many};

pub(super) async fn archive(
    handle: &WorkspaceHandle,
    database: Database,
    id: ThreadId,
) -> Result<OpResult> {
    handle.thread(&id)?;
    let at = handle.time()?;
    let writer = handle.shared.event_writer.write().await;
    let archived = database
        .call(move |store| store.archive_thread(&id, at))
        .await?;
    let approvals: Vec<_> = handle.update(|workspace, _| {
        archived
            .iter()
            .flat_map(|event| take_thread_replies(workspace, &event.thread_id))
            .collect()
    })?;
    remove_interactions(handle, approvals).await?;
    let ids: Vec<ThreadId> = archived
        .iter()
        .map(|event| event.thread_id.clone())
        .collect();
    crate::thread::resting::clear_many(handle, &ids).await?;
    set_archived(handle, archived, Some(at))?;
    drop(writer);
    handle.hold(Hold::Archive).await;
    super::agent::forget(handle, ids).await;
    Ok(OpResult::Done)
}

// The sidebar draws the row from this record, so the archive must land here before the tail
// (the agent files and a worktree's retirement) that the person does not wait for.
fn set_archived(handle: &WorkspaceHandle, events: Vec<Event>, at: Option<Timestamp>) -> Result<()> {
    handle.update(|workspace, cx| {
        workspace.touch();
        for event in events {
            if let Some(thread) = workspace.threads.get_mut(&event.thread_id) {
                thread.record.archived_at = at;
                let project_id = thread.record.project_id.clone();
                cx.emit(crate::WorkspaceEvent::Event {
                    event: Box::new(event),
                    project_id,
                });
            }
        }
        workspace.withdraw_delete_questions(cx);
        cx.emit(crate::WorkspaceEvent::Changed);
    })
}

pub(super) async fn unarchive(
    handle: &WorkspaceHandle,
    database: Database,
    id: ThreadId,
) -> Result<OpResult> {
    let record = handle.read_thread(&id, |thread| thread.record.clone())?;
    handle.refuse_removing_project(&record.project_id)?;
    if let Some(owner) = &record.lifecycle_owner_thread_id
        && handle.read_thread(owner, |thread| thread.record.archived_at.is_some())?
    {
        return Err(OpError::Invalid(
            "unarchive the lifecycle owner first".into(),
        ));
    }
    if record.environment_id.is_some() {
        crate::environment::restore(handle, id.clone()).await?;
    }
    let at = handle.time()?;
    let _writer = handle.shared.event_writer.write().await;
    let events = database
        .call(move |store| store.unarchive_thread(&id, at))
        .await?;
    set_archived(handle, events, None)?;
    Ok(OpResult::Done)
}

pub(super) async fn delete(
    handle: &WorkspaceHandle,
    database: Database,
    id: ThreadId,
    approval_thread_id: Option<ThreadId>,
    requester: Option<Requester>,
) -> Result<OpResult> {
    let (record, running) =
        handle.read_thread(&id, |thread| (thread.record.clone(), thread.running()))?;
    let title = &record.title;
    let lookup = id.clone();
    let blocked = database.call(move |store| refused(store, &lookup)).await?;
    if blocked {
        return Err(OpError::Invalid(
            "remove the worktree again before deleting this thread".into(),
        ));
    }
    let folders = environment::personal_folders(&database, id.clone()).await?;
    let auto_cleanup = can_auto_delete(
        handle,
        &database,
        &record,
        running,
        &folders,
        approval_thread_id.as_ref(),
    )
    .await?;
    if !auto_cleanup {
        let question = if folders.is_empty() {
            format!(
                "Delete “{title}”? Uncommitted work refuses the delete until the worktree is removed again."
            )
        } else {
            let described = environment::describe(&folders, &handle.runtime()?).await;
            format!(
                "Delete “{title}” and permanently delete {described}? Its files cannot be recovered. Uncommitted work refuses the delete until the worktree is removed again."
            )
        };
        handle
            .approve(approval_thread_id, requester, question, "Delete")
            .await?;
    }
    handle.hold(Hold::Delete).await;
    handle.thread(&id)?;
    let expected = folders
        .iter()
        .map(|folder| folder.environment.id.clone())
        .collect::<Vec<_>>();
    let at = handle.time()?;
    let deleted = database
        .call(move |store| store.delete_threads(std::slice::from_ref(&id), at, &expected))
        .await?;
    let ids = forget(handle, deleted)?;
    crate::thread::resting::clear_many(handle, &ids).await?;
    crate::environment::remove(handle, folders)?;
    handle.refresh().await?;
    super::agent::forget(handle, ids).await;
    Ok(OpResult::Done)
}

async fn can_auto_delete(
    handle: &WorkspaceHandle,
    database: &Database,
    record: &kg_domain::Thread,
    running: bool,
    folders: &[crate::environment::Retirement],
    caller: Option<&ThreadId>,
) -> Result<bool> {
    if record.visibility != kg_domain::Visibility::Hidden
        || running
        || !folders.is_empty()
        || caller.is_none_or(|id| record.lifecycle_owner_thread_id.as_ref() != Some(id))
    {
        return Ok(false);
    }
    let id = record.id.clone();
    let owned = database.call(move |store| store.owned_threads(&id)).await?;
    if owned.len() > 1 {
        return Ok(false);
    }
    let Some(env_id) = record.environment_id.as_ref() else {
        return Ok(true);
    };
    let environment = handle.update(|workspace, _| {
        workspace
            .environments
            .get(env_id)
            .map(|env| env.record.clone())
    })?;
    let Some(environment) = environment else {
        return Ok(false);
    };
    if !environment.provider.managed() {
        return Ok(false);
    }
    if environment.status == kg_domain::EnvironmentStatus::Destroyed || !environment.path.exists() {
        return Ok(true);
    }
    let path = environment.path;
    Ok(handle
        .runtime()?
        .spawn_blocking(move || {
            crate::host::git::git(&path, &["status", "--porcelain", "-uall"])
                .is_ok_and(|out| out.trim().is_empty())
        })
        .await)
}

fn forget(handle: &WorkspaceHandle, deleted: Vec<(Event, ProjectId)>) -> Result<Vec<ThreadId>> {
    let ids: Vec<ThreadId> = deleted
        .iter()
        .map(|(event, _)| event.thread_id.clone())
        .collect();
    let data_dir = handle.update(|workspace, _| workspace.data_dir().to_path_buf())?;
    // A thread's copies go with the thread the person approved deleting; a copy that cannot be
    // removed must not fail a delete that has already happened.
    for id in &ids {
        _ = std::fs::remove_dir_all(data_dir.join("attachments").join(&id.0));
    }
    handle.update(|workspace, cx| {
        forget_deleted(workspace, deleted, |event, project_id| {
            cx.emit(crate::WorkspaceEvent::Event {
                event: Box::new(event),
                project_id,
            });
        });
    })?;
    Ok(ids)
}

pub(crate) fn forget_deleted(
    workspace: &mut Workspace,
    deleted: Vec<(Event, ProjectId)>,
    mut emit: impl FnMut(Event, ProjectId),
) {
    workspace.touch();
    for (event, project_id) in deleted {
        take_thread_replies(workspace, &event.thread_id);
        super::terminal::kill(workspace, &event.thread_id);
        workspace.threads.remove(&event.thread_id);
        emit(event, project_id);
    }
}

/// Whether there is room to rewrite the file, which needs about its own size in free disk.
pub(crate) fn room_to_vacuum(file: u64, free: Option<u64>) -> bool {
    free.is_none_or(|free| free >= file)
}

// Up to `NAMED` titles in quotes, then the rest as one more item of the same list:
// "“A”, “B”, “C” and 2 more archived threads", so no second "and" starts a new sentence.
fn names(titles: &[String]) -> String {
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

#[cfg(test)]
mod tests {
    use super::names;

    fn titles(titles: &[&str]) -> Vec<String> {
        titles.iter().map(|title| (*title).to_owned()).collect()
    }

    #[test]
    fn the_delete_question_names_three_titles_then_counts_the_rest_once() {
        assert_eq!(
            names(&titles(&["Notes", "Queues", "Retry"])),
            "“Notes”, “Queues” and “Retry”"
        );
        assert_eq!(
            names(&titles(&["Notes", "Queues", "Retry", "Audit"])),
            "“Notes”, “Queues”, “Retry” and 1 more archived thread"
        );
        assert_eq!(
            names(&titles(&["Notes", "Queues", "Retry", "Audit", "Ship"])),
            "“Notes”, “Queues”, “Retry” and 2 more archived threads"
        );
    }
}
