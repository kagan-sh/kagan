use std::collections::BTreeSet;

use gpui_kit::{AppContext as _, AsyncApp, WeakEntity};
use kg_domain::{
    EnvironmentId, Event, InteractionOption, OpError, OpResult, ProjectId, Thread, ThreadId,
    Timestamp, prefs,
};

use crate::environment;
use crate::host::database::{Database, Result};
use crate::workspace::{DeleteAnswer, closed, time};
use crate::{Requester, Workspace, WorkspaceEvent};

use super::interaction::{remove_interactions, take_thread_replies};
use super::thread;

const DAY_MILLIS: i64 = 86_400_000;
const NAMED: usize = 3;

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
            let described = environment::describe(&folders, cx).await;
            format!(
                "Delete “{title}” and permanently delete {described}? Its files cannot be recovered. Uncommitted work refuses the delete until the worktree is removed again."
            )
        };
        crate::workspace::approve(approval_thread_id, requester, question, "Delete", cx).await?;
    }
    crate::workspace::hold(this, crate::workspace::Hold::Delete, cx).await;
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
    folders: &[crate::environment::Retirement],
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
    Ok(cx
        .background_spawn(async move {
            crate::host::git::git(&path, &["status", "--porcelain", "-uall"])
                .is_ok_and(|out| out.trim().is_empty())
        })
        .await)
}

pub(super) async fn delete_archived(
    this: &WeakEntity<Workspace>,
    database: Database,
    requester: Option<Requester>,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let outcome = delete_archived_in(this, &database, None, requester, cx).await?;
    Ok(match outcome {
        None => OpResult::Text("No archived threads.".into()),
        Some((count, history, skipped, space)) => OpResult::Text(format!(
            "{}{}",
            line(count, history, space),
            skipped_sentence(skipped)
        )),
    })
}

pub(super) async fn delete_archived_many(
    this: &WeakEntity<Workspace>,
    database: Database,
    ids: Vec<ThreadId>,
    requester: Option<Requester>,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let want: BTreeSet<ThreadId> = ids.into_iter().collect();
    if want.is_empty() {
        return Ok(OpResult::Text("No archived threads.".into()));
    }
    let outcome = delete_archived_in(this, &database, Some(want), requester, cx).await?;
    Ok(match outcome {
        None => OpResult::Text("No archived threads.".into()),
        Some((count, history, skipped, space)) => OpResult::Text(format!(
            "{}{}",
            line(count, history, space),
            skipped_sentence(skipped)
        )),
    })
}

async fn delete_archived_in(
    this: &WeakEntity<Workspace>,
    database: &Database,
    want: Option<BTreeSet<ThreadId>>,
    requester: Option<Requester>,
    cx: &mut AsyncApp,
) -> Result<Option<(usize, u64, usize, Space)>> {
    crate::workspace::hold(this, crate::workspace::Hold::Delete, cx).await;
    loop {
        let set = selected(database, want.as_ref()).await?;
        if set.count == 0 && set.skipped == 0 {
            return Ok(None);
        }
        if set.count == 0 {
            return Err(OpError::Invalid(
                "remove the worktree again before deleting the archived threads".into(),
            ));
        }
        let question = question(&set, cx).await;
        let answer =
            crate::workspace::ask_archived_delete(question.clone(), requester.clone(), cx).await;
        // A restore, or an archive, changed the set: ask again with the words the set now has, so
        // the person deletes what the question names.
        let fresh = selected(database, want.as_ref()).await?;
        if fresh.ids != set.ids || fresh.skipped != set.skipped {
            continue;
        }
        match answer? {
            DeleteAnswer::Chosen(option) if option == InteractionOption::APPROVE => {
                let (count, history, skipped, space) =
                    commit_archived(this, database, fresh, cx).await?;
                return Ok(Some((count, history, skipped, space)));
            }
            DeleteAnswer::Chosen(_) => {
                return Err(OpError::Invalid(format!("declined: {question}")));
            }
            DeleteAnswer::Withdrawn => {}
        }
    }
}

async fn commit_archived(
    this: &WeakEntity<Workspace>,
    database: &Database,
    archived: Archived,
    cx: &mut AsyncApp,
) -> Result<(usize, u64, usize, Space)> {
    this.update(cx, |workspace, cx| {
        workspace.freeing_space = true;
        cx.emit(WorkspaceEvent::Changed);
        cx.notify();
    })
    .map_err(closed)?;
    let Archived {
        count,
        history,
        skipped,
        roots,
        expected,
        folders,
        ..
    } = archived;
    let at = time(this, cx)?;
    let deleted = database
        .call(move |store| store.delete_threads(&roots, at, &expected))
        .await;
    let outcome = async {
        let deleted = deleted?;
        let ids = forget(this, deleted, cx)?;
        Workspace::remove(this, folders, cx)?;
        Workspace::refresh(this, cx).await?;
        super::agent::forget(this, ids, cx).await;
        shrink(this, database, cx).await
    }
    .await;
    this.update(cx, |workspace, cx| {
        workspace.freeing_space = false;
        cx.emit(WorkspaceEvent::Changed);
        cx.notify();
    })
    .map_err(closed)?;
    outcome.map(|space| (count, history, skipped, space))
}

struct Archived {
    titles: Vec<String>,
    // Every archived thread: the set the question names, read again after the answer.
    ids: BTreeSet<ThreadId>,
    roots: Vec<ThreadId>,
    count: usize,
    history: u64,
    folders: Vec<environment::Retirement>,
    expected: Vec<EnvironmentId>,
    skipped: usize,
}

async fn selected(database: &Database, want: Option<&BTreeSet<ThreadId>>) -> Result<Archived> {
    let want = want.cloned();
    database
        .call(move |store| {
            let threads = store.all_threads()?;
            let mut archived: Vec<&Thread> = threads
                .iter()
                .filter(|thread| thread.archived_at.is_some())
                .collect();
            if let Some(want) = want {
                let mut ids: BTreeSet<ThreadId> =
                    archived.iter().map(|thread| thread.id.clone()).collect();
                let mut grown = BTreeSet::new();
                for id in &want {
                    for owned in store.owned_threads(id)? {
                        if ids.contains(&owned) {
                            grown.insert(owned);
                        }
                    }
                }
                ids = grown;
                archived.retain(|thread| ids.contains(&thread.id));
            }
            let ids: BTreeSet<ThreadId> = archived.iter().map(|thread| thread.id.clone()).collect();
            // A thread its lifecycle owner deletes with it is not a root of its own.
            let roots: Vec<ThreadId> = archived
                .iter()
                .filter(|thread| {
                    thread
                        .lifecycle_owner_thread_id
                        .as_ref()
                        .is_none_or(|owner| !ids.contains(owner))
                })
                .map(|thread| thread.id.clone())
                .collect();
            // A root whose worktree removal was refused stays archived with its tree; the rest go.
            let mut deletable = Vec::new();
            let mut kept = BTreeSet::new();
            for root in roots {
                if refused(store, &root)? {
                    kept.extend(
                        store
                            .owned_threads(&root)?
                            .into_iter()
                            .filter(|id| ids.contains(id)),
                    );
                } else {
                    deletable.push(root);
                }
            }
            archived.retain(|thread| !kept.contains(&thread.id));
            let mut expected = BTreeSet::new();
            let mut folders: Vec<environment::Retirement> = Vec::new();
            for (_, found) in store.personal_folders_of(&deletable)? {
                for folder in found {
                    if !expected.insert(folder.id.clone()) {
                        continue;
                    }
                    let project = store
                        .project(&folder.project_id)?
                        .map(|project| project.path);
                    folders.push(environment::Retirement {
                        environment: folder,
                        project: project.unwrap_or_default(),
                    });
                }
            }
            let deletable: Vec<ThreadId> =
                archived.iter().map(|thread| thread.id.clone()).collect();
            Ok(Archived {
                titles: archived.iter().map(|thread| thread.title.clone()).collect(),
                ids: deletable.iter().cloned().collect(),
                count: archived.len(),
                history: store.archived_history_bytes_in(&deletable.iter().cloned().collect())?,
                roots: deletable,
                folders,
                expected: expected.into_iter().collect(),
                skipped: kept.len(),
            })
        })
        .await
}

async fn question(archived: &Archived, cx: &mut AsyncApp) -> String {
    let mut text = format!(
        "Delete {}? It removes {} {} and {} of history.",
        names(&archived.titles),
        archived.count,
        threads(archived.count),
        size(archived.history),
    );
    append_folders(&mut text, archived, cx).await;
    format!("{text}{}", skipped_sentence(archived.skipped))
}

fn skipped_sentence(skipped: usize) -> String {
    if skipped == 0 {
        return String::new();
    }
    if skipped == 1 {
        " 1 thread with a kept worktree stays archived.".into()
    } else {
        format!(" {skipped} threads with kept worktrees stay archived.")
    }
}

async fn append_folders(text: &mut String, archived: &Archived, cx: &mut AsyncApp) {
    if archived.folders.is_empty() {
        return;
    }
    let described = environment::describe(&archived.folders, cx).await;
    let files = if archived.folders.len() == 1 {
        "its"
    } else {
        "their"
    };
    *text = format!(
        "{text} It also permanently deletes {described}; {files} files cannot be recovered."
    );
}

// Whether deleting the tree at `root` would leave a worktree whose removal was refused: decision 28
// refuses that delete until Remove again, and its folder still holds the uncommitted work.
fn refused(store: &kg_store::Store, root: &ThreadId) -> kg_store::Result<bool> {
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

/// Deletes what the age limit covers: archived threads older than the saved number of days, never
/// a thread in a personal folder the batch would destroy or one that would leave a refused
/// worktree, and never a tree with a younger thread.
pub(crate) async fn sweep_archived(
    this: &WeakEntity<Workspace>,
    cx: &mut AsyncApp,
) -> Result<bool> {
    let database = crate::workspace::database(this, cx)?;
    let days = database
        .call(|store| {
            let on = store
                .setting(prefs::DELETE_ARCHIVED)?
                .and_then(|value| value.as_bool())
                .unwrap_or(false);
            if !on {
                return Ok(None);
            }
            Ok(Some(
                store
                    .setting(prefs::DELETE_ARCHIVED_DAYS)?
                    .and_then(|value| value.as_u64())
                    .and_then(prefs::delete_archived_days)
                    .map_or(i64::from(prefs::DELETE_ARCHIVED_DAYS_DEFAULT), i64::from),
            ))
        })
        .await?;
    let Some(days) = days else {
        return Ok(false);
    };
    let at = time(this, cx)?;
    let before = Timestamp(at.0.saturating_sub(days.saturating_mul(DAY_MILLIS)));
    let deleted = database
        .call(move |store| delete_old(store, before, at))
        .await?;
    if deleted.is_empty() {
        return Ok(false);
    }
    let ids = forget(this, deleted, cx)?;
    super::agent::forget(this, ids, cx).await;
    this.update(cx, Workspace::withdraw_delete_questions)
        .map_err(closed)?;
    Ok(true)
}

fn delete_old(
    store: &mut kg_store::Store,
    before: Timestamp,
    at: Timestamp,
) -> kg_store::Result<Vec<(Event, ProjectId)>> {
    let threads = store.all_threads()?;
    let archived: BTreeSet<ThreadId> = threads
        .iter()
        .filter(|thread| thread.archived_at.is_some())
        .map(|thread| thread.id.clone())
        .collect();
    let roots: Vec<ThreadId> = threads
        .iter()
        .filter(|thread| {
            archived.contains(&thread.id)
                && thread
                    .lifecycle_owner_thread_id
                    .as_ref()
                    .is_none_or(|owner| !archived.contains(owner))
                && thread.archived_at.is_some_and(|when| when <= before)
        })
        .map(|thread| thread.id.clone())
        .collect();
    // A root that shares a personal folder with another root of this batch would ask one delete to
    // destroy a folder the batch removes: the age limit never removes one, so both stay archived.
    let guarded: BTreeSet<ThreadId> = store
        .personal_folders_of(&roots)?
        .into_iter()
        .filter(|(_, folders)| !folders.is_empty())
        .map(|(root, _)| root)
        .collect();
    let mut deletable = Vec::new();
    for root in roots {
        let mut old = true;
        for id in store.owned_threads(&root)? {
            old &= store
                .thread(&id)?
                .and_then(|thread| thread.archived_at)
                .is_some_and(|when| when <= before);
        }
        if !old || guarded.contains(&root) || refused(store, &root)? {
            continue;
        }
        deletable.push(root);
    }
    if deletable.is_empty() {
        return Ok(Vec::new());
    }
    store.delete_threads(&deletable, at, &[])
}

// Forgets the deleted threads in the window: their attachments, their rows, their runs and their
// files, in the one place both deletes use.
fn forget(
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

/// Whether there is room to rewrite the file, which needs about its own size in free disk.
pub(crate) fn room_to_vacuum(file: u64, free: Option<u64>) -> bool {
    free.is_none_or(|free| free >= file)
}

#[derive(Clone, Copy)]
enum Space {
    Shrunk(u64),
    Kept { needs: u64 },
}

async fn shrink(
    this: &WeakEntity<Workspace>,
    database: &Database,
    cx: &mut AsyncApp,
) -> Result<Space> {
    let needs = database.call(|store| store.bytes()).await?;
    let data_dir = this
        .update(cx, |workspace, _| workspace.data_dir().to_path_buf())
        .map_err(closed)?;
    if !room_to_vacuum(needs, crate::host::disk::free_bytes(&data_dir)) {
        return Ok(Space::Kept { needs });
    }
    crate::workspace::hold(this, crate::workspace::Hold::Vacuum, cx).await;
    database.call(kg_store::Store::vacuum).await?;
    Ok(Space::Shrunk(database.call(|store| store.bytes()).await?))
}

fn line(count: usize, history: u64, space: Space) -> String {
    let text = format!(
        "Deleted {count} {} and {} of history.",
        threads(count),
        size(history)
    );
    format!("{text}{}", space_line(space))
}

fn space_line(space: Space) -> String {
    match space {
        Space::Shrunk(bytes) => format!(" The file is now {}.", size(bytes)),
        Space::Kept { needs } => format!(
            " Not enough free disk to shrink it: that needs about {}.",
            size(needs)
        ),
    }
}

fn threads(count: usize) -> &'static str {
    if count == 1 {
        "archived thread"
    } else {
        "archived threads"
    }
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

const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];

fn size(bytes: u64) -> String {
    let mut unit = 0;
    let mut scale = 1_u64;
    while bytes >= scale * 1024 && unit + 1 < UNITS.len() {
        scale *= 1024;
        unit += 1;
    }
    if unit == 0 {
        return format!("{bytes} B");
    }
    let tenths = bytes * 10 / scale;
    format!("{}.{} {}", tenths / 10, tenths % 10, UNITS[unit])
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
