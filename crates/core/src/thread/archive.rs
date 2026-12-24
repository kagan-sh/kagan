use gpui::{AsyncApp, WeakEntity};
use kg_domain::{Event, OpError, OpResult, ThreadId, Timestamp};

use crate::environment;
use crate::host::database::{Database, Result};
use crate::workspace::{clock::closed, clock::runtime, clock::time};
use crate::{
    workspace::core::Workspace, workspace::core::WorkspaceEvent, workspace::waiting::Requester,
};

use super::interaction::{remove_interactions, take_thread_replies};
use crate::thread::lookup::thread;
use shared::{forget, refused};

mod purge;
pub(crate) mod shared;

// Whether deleting the tree at `root` would leave a worktree whose removal was refused
// refuses that delete until Remove again, and its folder still holds the uncommitted work.

pub(crate) use purge::sweep_archived;
pub(super) use purge::{delete_archived, delete_archived_many};
pub(crate) use shared::forget_deleted;

pub(super) async fn archive(
    this: &WeakEntity<Workspace>,
    database: Database,
    id: ThreadId,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    thread(this, &id, cx)?;
    let at = time(this, cx)?;
    let archived = database
        .call(move |store| store.archive_thread(&id, at))
        .await?;
    let approvals: Vec<_> = this
        .update(cx, |workspace, _| {
            archived
                .iter()
                .flat_map(|event| take_thread_replies(workspace, &event.thread_id))
                .collect()
        })
        .map_err(closed)?;
    remove_interactions(this, approvals, cx).await?;
    let ids = archived
        .iter()
        .map(|event| event.thread_id.clone())
        .collect();
    set_archived(this, archived, Some(at), cx)?;
    crate::workspace::core::hold(this, crate::workspace::core::Hold::Archive, cx).await;
    super::agent::forget(this, ids, cx).await;
    Ok(OpResult::Done)
}

// The sidebar draws the row from this record, so the archive must land here before the tail
// (the agent files and a worktree's retirement) that the person does not wait for.
fn set_archived(
    this: &WeakEntity<Workspace>,
    events: Vec<Event>,
    at: Option<Timestamp>,
    cx: &mut AsyncApp,
) -> Result<()> {
    this.update(cx, |workspace, cx| {
        workspace.touch();
        for event in events {
            if let Some(thread) = workspace.threads.get(&event.thread_id) {
                let project_id = thread.update(cx, |thread, cx| {
                    thread.record.archived_at = at;
                    cx.notify();
                    thread.record.project_id.clone()
                });
                cx.emit(WorkspaceEvent::Event {
                    event: Box::new(event),
                    project_id,
                });
            }
        }
        workspace.withdraw_delete_questions(cx);
        cx.emit(WorkspaceEvent::Changed);
        cx.notify();
    })
    .map_err(closed)
}

pub(super) async fn unarchive(
    this: &WeakEntity<Workspace>,
    database: Database,
    id: ThreadId,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let record = thread(this, &id, cx)?.read_with(cx, |thread, _| thread.record.clone());
    if let Some(owner) = &record.lifecycle_owner_thread_id {
        let owner = thread(this, owner, cx)?;
        if owner.read_with(cx, |thread, _| thread.record.archived_at.is_some()) {
            return Err(OpError::Invalid(
                "unarchive the lifecycle owner first".into(),
            ));
        }
    }
    if record.environment_id.is_some() {
        crate::environment::restore(this, id.clone(), cx).await?;
    }
    let at = time(this, cx)?;
    let events = database
        .call(move |store| store.unarchive_thread(&id, at))
        .await?;
    set_archived(this, events, None, cx)?;
    Ok(OpResult::Done)
}

pub(super) async fn delete(
    this: &WeakEntity<Workspace>,
    database: Database,
    id: ThreadId,
    approval_thread_id: Option<ThreadId>,
    requester: Option<Requester>,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let (record, running) =
        thread(this, &id, cx)?.read_with(cx, |thread, _| (thread.record.clone(), thread.running()));
    let title = record.title.clone();
    let lookup = id.clone();
    let blocked = database.call(move |store| refused(store, &lookup)).await?;
    if blocked {
        return Err(OpError::Invalid(
            "remove the worktree again before deleting this thread".into(),
        ));
    }
    let folders = environment::personal_folders(&database, id.clone()).await?;
    let auto_cleanup = can_auto_delete(
        this,
        &database,
        &record,
        running,
        &folders,
        approval_thread_id.as_ref(),
        cx,
    )
    .await?;
    if !auto_cleanup {
        let question = if folders.is_empty() {
            format!(
                "Delete “{title}”? Uncommitted work refuses the delete until the worktree is removed again."
            )
        } else {
            let described = environment::describe(&folders, &runtime(this, cx)?).await;
            format!(
                "Delete “{title}” and permanently delete {described}? Its files cannot be recovered. Uncommitted work refuses the delete until the worktree is removed again."
            )
        };
        crate::workspace::questions::approve(approval_thread_id, requester, question, "Delete", cx)
            .await?;
    }
    crate::workspace::core::hold(this, crate::workspace::core::Hold::Delete, cx).await;
    thread(this, &id, cx)?;
    let expected = folders
        .iter()
        .map(|folder| folder.environment.id.clone())
        .collect::<Vec<_>>();
    let lookup = id.clone();
    let at = time(this, cx)?;
    let deleted = database
        .call(move |store| store.delete_threads(std::slice::from_ref(&lookup), at, &expected))
        .await?;
    let ids = forget(this, deleted, cx)?;
    Workspace::remove(this, folders, cx)?;
    Workspace::refresh(this, cx).await?;
    super::agent::forget(this, ids, cx).await;
    Ok(OpResult::Done)
}

async fn can_auto_delete(
    this: &WeakEntity<Workspace>,
    database: &Database,
    record: &kg_domain::Thread,
    running: bool,
    folders: &[crate::environment::types::Retirement],
    caller: Option<&ThreadId>,
    cx: &mut AsyncApp,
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
    let environment = this
        .update(cx, |workspace, cx| {
            workspace
                .environments
                .get(env_id)
                .map(|env| env.read(cx).record.clone())
        })
        .map_err(closed)?;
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
    Ok(runtime(this, cx)?
        .spawn_blocking(move || {
            crate::host::git::git(&path, &["status", "--porcelain", "-uall"])
                .is_ok_and(|out| out.trim().is_empty())
        })
        .await)
}

#[cfg(test)]
mod tests {
    use super::shared::names;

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
