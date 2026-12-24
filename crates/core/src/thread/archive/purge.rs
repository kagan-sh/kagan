use std::collections::BTreeSet;

use gpui::{AsyncApp, WeakEntity};
use kg_domain::{
    EnvironmentId, Event, InteractionOption, OpError, OpResult, ProjectId, Thread, ThreadId,
    Timestamp, prefs,
};

use super::shared::{forget, names, refused, room_to_vacuum};

use crate::environment;
use crate::host::database::{Database, Result};
use crate::runtime::Runtime;
use crate::workspace::{clock::closed, clock::time, waiting::DeleteAnswer};
use crate::{
    workspace::core::Workspace, workspace::core::WorkspaceEvent, workspace::waiting::Requester,
};

const DAY_MILLIS: i64 = 86_400_000;

pub(in crate::thread) async fn delete_archived(
    this: &WeakEntity<Workspace>,
    database: Database,
    requester: Option<Requester>,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    delete_archived_in(this, &database, None, requester, cx).await
}

pub(in crate::thread) async fn delete_archived_many(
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
    delete_archived_in(this, &database, Some(want), requester, cx).await
}

async fn delete_archived_in(
    this: &WeakEntity<Workspace>,
    database: &Database,
    want: Option<BTreeSet<ThreadId>>,
    requester: Option<Requester>,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let runtime = crate::workspace::clock::runtime(this, cx)?;
    loop {
        let set = selected(database, want.as_ref()).await?;
        if set.count == 0 && set.skipped == 0 {
            return Ok(OpResult::Text("No archived threads.".into()));
        }
        if set.count == 0 {
            return Err(OpError::Invalid(
                "remove the worktree again before deleting the archived threads".into(),
            ));
        }
        let question = question(&set, &runtime).await;
        let answer = crate::workspace::questions::ask_archived_delete(
            question.clone(),
            requester.clone(),
            cx,
        )
        .await;
        // A restore, an archive, or a folder change leaves the set behind: ask again with the
        // words the set now has. The commit passes the asked set's folders, so `delete_threads`
        // refuses a folder that changed after the question.
        let fresh = selected(database, want.as_ref()).await?;
        if fresh.ids != set.ids || fresh.skipped != set.skipped || fresh.expected != set.expected {
            continue;
        }
        match answer? {
            DeleteAnswer::Chosen(option) if option == InteractionOption::APPROVE => {
                let (count, history, skipped, space) =
                    commit_archived(this, database, set, cx).await?;
                return Ok(OpResult::Text(format!(
                    "{}{}",
                    line(count, history, space),
                    skipped_sentence(skipped)
                )));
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
    crate::workspace::core::hold(this, crate::workspace::core::Hold::Delete, cx).await;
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
        crate::thread::agent::forget(this, ids, cx).await;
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
    folders: Vec<environment::types::Retirement>,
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
                    if !ids.contains(id) {
                        continue;
                    }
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
            let mut deletable_roots = Vec::new();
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
                    deletable_roots.push(root);
                }
            }
            archived.retain(|thread| !kept.contains(&thread.id));
            let mut expected = BTreeSet::new();
            let mut folders: Vec<environment::types::Retirement> = Vec::new();
            for (_, found) in store.personal_folders_of(&deletable_roots)? {
                for folder in found {
                    if !expected.insert(folder.id.clone()) {
                        continue;
                    }
                    let project = store
                        .project(&folder.project_id)?
                        .map(|project| project.path);
                    folders.push(environment::types::Retirement {
                        environment: folder,
                        project: project.unwrap_or_default(),
                    });
                }
            }
            let deletable_ids: BTreeSet<ThreadId> =
                archived.iter().map(|thread| thread.id.clone()).collect();
            Ok(Archived {
                titles: archived.iter().map(|thread| thread.title.clone()).collect(),
                count: archived.len(),
                history: store.archived_history_bytes_in(&deletable_ids)?,
                ids: deletable_ids,
                roots: deletable_roots,
                folders,
                expected: expected.into_iter().collect(),
                skipped: kept.len(),
            })
        })
        .await
}

async fn question(archived: &Archived, runtime: &Runtime) -> String {
    let mut text = format!(
        "Delete {}? It removes {} {} and {} of history.",
        names(&archived.titles),
        archived.count,
        threads(archived.count),
        size(archived.history),
    );
    append_folders(&mut text, archived, runtime).await;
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

async fn append_folders(text: &mut String, archived: &Archived, runtime: &Runtime) {
    if archived.folders.is_empty() {
        return;
    }
    let described = environment::describe(&archived.folders, runtime).await;
    let files = if archived.folders.len() == 1 {
        "its"
    } else {
        "their"
    };
    *text = format!(
        "{text} It also permanently deletes {described}; {files} files cannot be recovered."
    );
}

/// Deletes what the age limit covers: archived threads older than the saved number of days, never
/// a thread in a personal folder the batch would destroy or one that would leave a refused
/// worktree, and never a tree with a younger thread.
pub(crate) async fn sweep_archived(
    this: &WeakEntity<Workspace>,
    cx: &mut AsyncApp,
) -> Result<bool> {
    let database = crate::workspace::clock::database(this, cx)?;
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
    crate::thread::agent::forget(this, ids, cx).await;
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
    crate::workspace::core::hold(this, crate::workspace::core::Hold::Vacuum, cx).await;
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
