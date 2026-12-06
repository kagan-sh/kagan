use gpui_kit::{AsyncApp, WeakEntity};
use kg_domain::{Event, OpError, OpResult, ThreadId, Timestamp};

use crate::environment;
use crate::host::database::{Database, Result};
use crate::workspace::{closed, time};
use crate::{Requester, Workspace, WorkspaceEvent};

use super::interaction::{remove_interactions, take_thread_replies};
use super::thread;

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
    crate::workspace::hold(this, crate::workspace::Hold::Archive, cx).await;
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
        for event in events {
            if let Some(thread) = workspace.threads.get(&event.thread_id) {
                thread.update(cx, |thread, cx| {
                    thread.record.archived_at = at;
                    cx.notify();
                });
            }
            let project_id = workspace
                .threads
                .get(&event.thread_id)
                .map(|thread| thread.read(cx).record.project_id.clone());
            if let Some(project_id) = project_id {
                cx.emit(WorkspaceEvent::Event {
                    event: Box::new(event),
                    project_id,
                });
            }
        }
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
    let title = thread(this, &id, cx)?.read_with(cx, |thread, _| thread.record.title.clone());
    let lookup = id.clone();
    let blocked = database
        .call(move |store| {
            for thread_id in store.owned_threads(&lookup)? {
                let Some(thread) = store.thread(&thread_id)? else {
                    continue;
                };
                let Some(environment_id) = thread.environment_id else {
                    continue;
                };
                if store
                    .environment(&environment_id)?
                    .is_some_and(|environment| environment.error.is_some())
                {
                    return Ok(true);
                }
            }
            Ok(false)
        })
        .await?;
    if blocked {
        return Err(OpError::Invalid(
            "remove the worktree again before deleting this thread".into(),
        ));
    }
    let folders = environment::personal_folders(&database, id.clone()).await?;
    let question = if folders.is_empty() {
        format!("Delete “{title}”?")
    } else {
        let described = environment::describe(&folders, cx).await;
        format!(
            "Delete “{title}” and permanently delete {described}? Its files cannot be recovered."
        )
    };
    crate::workspace::approve(approval_thread_id, requester, question, "Delete", cx).await?;
    crate::workspace::hold(this, crate::workspace::Hold::Delete, cx).await;
    thread(this, &id, cx)?;
    let expected = folders
        .iter()
        .map(|folder| folder.environment.id.clone())
        .collect::<Vec<_>>();
    let lookup = id.clone();
    let at = time(this, cx)?;
    let deleted = database
        .call(move |store| store.delete_thread(&lookup, at, &expected))
        .await?;
    let ids = deleted
        .iter()
        .map(|(event, _)| event.thread_id.clone())
        .collect::<Vec<_>>();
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
    Workspace::remove(this, folders, cx)?;
    Workspace::refresh(this, cx).await?;
    super::agent::forget(this, ids, cx).await;
    Ok(OpResult::Done)
}

pub(crate) fn forget_deleted(
    workspace: &mut Workspace,
    deleted: Vec<(kg_domain::Event, kg_domain::ProjectId)>,
    cx: &mut gpui_kit::Context<Workspace>,
) {
    for (event, project_id) in deleted {
        take_thread_replies(workspace, &event.thread_id);
        super::terminal::kill(workspace, &event.thread_id);
        workspace.threads.remove(&event.thread_id);
        workspace.tasks.remove(&event.thread_id);
        cx.emit(crate::WorkspaceEvent::Event {
            event: Box::new(event),
            project_id,
        });
    }
    cx.notify();
}
