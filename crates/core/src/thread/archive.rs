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

#[expect(
    clippy::await_holding_invalid_type,
    reason = "the event writer gate keeps archive ordering across the database call and workspace update"
)]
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
        workspace.changed(cx);
    })
}

#[expect(
    clippy::await_holding_invalid_type,
    reason = "the event writer gate keeps unarchive ordering across the database call and workspace update"
)]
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

mod purge {
    use std::collections::BTreeSet;

    use kg_domain::{
        EnvironmentId, Event, InteractionOption, OpError, OpResult, ProjectId, Thread, ThreadId,
        Timestamp, prefs,
    };

    use super::{Tree, forget, names, room_to_vacuum};

    use crate::Requester;
    use crate::environment;
    use crate::host::database::{Database, Result};
    use crate::runtime::Runtime;
    use crate::workspace::{DeleteAnswer, WorkspaceHandle};

    const DAY_MILLIS: i64 = 86_400_000;

    pub(in crate::thread) async fn delete_archived(
        handle: &WorkspaceHandle,
        database: Database,
        requester: Option<Requester>,
    ) -> Result<OpResult> {
        delete_archived_in(handle, &database, None, requester).await
    }

    pub(in crate::thread) async fn delete_archived_many(
        handle: &WorkspaceHandle,
        database: Database,
        ids: Vec<ThreadId>,
        requester: Option<Requester>,
    ) -> Result<OpResult> {
        let want: BTreeSet<ThreadId> = ids.into_iter().collect();
        if want.is_empty() {
            return Ok(OpResult::Text("No archived threads.".into()));
        }
        delete_archived_in(handle, &database, Some(want), requester).await
    }

    async fn delete_archived_in(
        handle: &WorkspaceHandle,
        database: &Database,
        want: Option<BTreeSet<ThreadId>>,
        requester: Option<Requester>,
    ) -> Result<OpResult> {
        let runtime = handle.runtime()?;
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
            let ask_question = question.clone();
            let ask_requester = requester.clone();
            let answer =
                crate::workspace::ask_archived_delete(ask_question, ask_requester, handle).await;
            let fresh = selected(database, want.as_ref()).await?;
            if fresh.ids != set.ids
                || fresh.skipped != set.skipped
                || fresh.expected != set.expected
            {
                continue;
            }
            match answer? {
                DeleteAnswer::Chosen(option) if option == InteractionOption::APPROVE => {
                    let (count, history, skipped, space) =
                        commit_archived(handle, database, set).await?;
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
        handle: &WorkspaceHandle,
        database: &Database,
        archived: Archived,
    ) -> Result<(usize, u64, usize, Space)> {
        handle.hold(crate::workspace::Hold::Delete).await;
        handle.update(|workspace, cx| {
            workspace.freeing_space = true;
            workspace.emit_changed(cx);
        })?;
        let Archived {
            count,
            history,
            skipped,
            roots,
            expected,
            folders,
            ..
        } = archived;
        let at = handle.time()?;
        let deleted = database
            .call(move |store| store.delete_threads(&roots, at, &expected))
            .await;
        let outcome = async {
            let deleted = deleted?;
            let ids = forget(handle, deleted)?;
            crate::thread::resting::clear_many(handle, &ids).await?;
            crate::environment::remove(handle, folders)?;
            handle.refresh().await?;
            crate::thread::agent::forget(handle, ids).await;
            shrink(handle, database).await
        }
        .await;
        handle.update(|workspace, cx| {
            workspace.freeing_space = false;
            workspace.emit_changed(cx);
        })?;
        outcome.map(|space| (count, history, skipped, space))
    }

    struct Archived {
        titles: Vec<String>,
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
                let environments = store.all_environments()?;
                let tree = Tree::new(&threads, &environments);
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
                        for owned in tree.owned(id) {
                            if ids.contains(&owned) {
                                grown.insert(owned);
                            }
                        }
                    }
                    ids = grown;
                    archived.retain(|thread| ids.contains(&thread.id));
                }
                let ids: BTreeSet<ThreadId> =
                    archived.iter().map(|thread| thread.id.clone()).collect();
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
                let mut deletable_roots = Vec::new();
                let mut kept = BTreeSet::new();
                for root in roots {
                    if tree.refused(&root) {
                        kept.extend(tree.owned(&root).into_iter().filter(|id| ids.contains(id)));
                    } else {
                        deletable_roots.push(root);
                    }
                }
                archived.retain(|thread| !kept.contains(&thread.id));
                let mut expected = BTreeSet::new();
                let mut folders: Vec<environment::Retirement> = Vec::new();
                let owned: Vec<(ThreadId, Vec<ThreadId>)> = deletable_roots
                    .iter()
                    .map(|root| (root.clone(), tree.owned(root)))
                    .collect();
                let projects: std::collections::HashMap<ProjectId, std::path::PathBuf> = store
                    .projects()?
                    .into_iter()
                    .map(|project| (project.id, project.path))
                    .collect();
                for (_, found) in store.personal_folders_for(&owned)? {
                    for folder in found {
                        if !expected.insert(folder.id.clone()) {
                            continue;
                        }
                        let project = projects.get(&folder.project_id).cloned();
                        folders.push(environment::Retirement::new(
                            folder,
                            project.unwrap_or_default(),
                        ));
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

    pub(crate) async fn sweep_archived(handle: &WorkspaceHandle) -> Result<bool> {
        let database = handle.database()?;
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
        let at = handle.time()?;
        let before = Timestamp(at.0.saturating_sub(days.saturating_mul(DAY_MILLIS)));
        let deleted = database
            .call(move |store| delete_old(store, before, at))
            .await?;
        if deleted.is_empty() {
            return Ok(false);
        }
        let ids = forget(handle, deleted)?;
        crate::thread::resting::clear_many(handle, &ids).await?;
        crate::thread::agent::forget(handle, ids).await;
        handle.update(crate::workspace::Workspace::withdraw_delete_questions)?;
        Ok(true)
    }

    fn delete_old(
        store: &mut kg_store::Store,
        before: Timestamp,
        at: Timestamp,
    ) -> kg_store::Result<Vec<(Event, ProjectId)>> {
        let threads = store.all_threads()?;
        let environments = store.all_environments()?;
        let tree = Tree::new(&threads, &environments);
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
        let owned: Vec<(ThreadId, Vec<ThreadId>)> = roots
            .iter()
            .map(|root| (root.clone(), tree.owned(root)))
            .collect();
        let guarded: BTreeSet<ThreadId> = store
            .personal_folders_for(&owned)?
            .into_iter()
            .filter(|(_, folders)| !folders.is_empty())
            .map(|(root, _)| root)
            .collect();
        let mut deletable = Vec::new();
        for (root, ids) in owned {
            let old = ids.iter().all(|id| {
                tree.thread(id)
                    .and_then(|thread| thread.archived_at)
                    .is_some_and(|when| when <= before)
            });
            if !old || guarded.contains(&root) || tree.refused(&root) {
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

    async fn shrink(handle: &WorkspaceHandle, database: &Database) -> Result<Space> {
        let needs = database.call(|store| store.bytes()).await?;
        let data_dir = handle.update(|workspace, _| workspace.data_dir().to_path_buf())?;
        if !room_to_vacuum(needs, crate::host::disk::free_bytes(&data_dir)) {
            return Ok(Space::Kept { needs });
        }
        handle.hold(crate::workspace::Hold::Vacuum).await;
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
}
