use std::collections::BTreeSet;

use kg_domain::{
    EventKind, OpResult, Thread, ThreadId, ThreadStatus, Timestamp, ToolCall, ToolStatus,
    TurnOutcome,
};

use crate::common::now;
use crate::host::database::Result;
use crate::thread::clear_pending;
use crate::workspace::WorkspaceHandle;
use kg_store::{OpenTurn, Store};

pub(crate) async fn sweep(handle: &WorkspaceHandle) -> Result<OpResult> {
    let (changed, retirements) = crate::environment::sweep(handle).await?;
    let purge = handle.update(|workspace, _| {
        let now = workspace.clock_now();
        if workspace.archive_purge_due(now) {
            workspace.mark_archive_purge(now);
            true
        } else {
            false
        }
    })?;
    let cleaned = if purge {
        crate::thread::sweep_archived(handle).await?
    } else {
        false
    };
    if changed || cleaned {
        handle.refresh().await?;
    }
    crate::environment::remove(handle, retirements)?;
    Ok(OpResult::Done)
}

pub(crate) async fn leftovers(handle: &WorkspaceHandle) -> Result<OpResult> {
    let leftovers = crate::environment::leftovers(handle).await?;
    crate::environment::remove(handle, leftovers)?;
    Ok(OpResult::Done)
}

pub(crate) use crate::thread::resting::{resume_threads, set_resume_threads};

pub(crate) fn interrupted(store: &mut Store) -> kg_store::Result<()> {
    let at = now();
    let resume = resume_threads(store)?;
    for mut record in store.all_threads()? {
        let kept = record.archived_at.is_none() && left_running(&record, &resume);
        let fails = record.status.running() && !kept;
        if record.status.running() || resume.contains(&record.id) {
            close_stale_turn(
                store,
                &record,
                if fails { Tell::Nobody } else { Tell::Parent },
            )?;
        }
        if fails {
            let starting = record.status == ThreadStatus::Starting;
            fail_left(store, &mut record, at, starting)?;
        }
        clear_pending(store, &record.id)?;
    }
    close_left_environments(store)
}

fn left_running(record: &Thread, resume: &BTreeSet<ThreadId>) -> bool {
    record.status.live() || (record.status == ThreadStatus::Stopping && resume.contains(&record.id))
}

#[derive(Clone, Copy)]
enum Tell {
    Parent,
    Nobody,
}

// A quit writes no turn's end, so the next open closes the turn it left open, the calls that
// turn ran, and tells a parent why.
fn close_stale_turn(store: &mut Store, record: &Thread, tell: Tell) -> kg_store::Result<()> {
    let Some(open) = store.open_turn(&record.id)? else {
        return Ok(());
    };
    let notice = match tell {
        Tell::Nobody => None,
        Tell::Parent => notice_to_parent(
            store,
            record,
            format!(
                "Child thread \"{}\" was interrupted by a restart.",
                record.title
            ),
        )?,
    };
    store.recover_thread(record, open.last_at, interrupted_turn(open), notice)
}

fn interrupted_turn(open: OpenTurn) -> impl Iterator<Item = EventKind> {
    let calls = open.calls.into_iter().map(|id| {
        EventKind::Tool(ToolCall {
            id,
            status: Some(ToolStatus::Interrupted),
            ..Default::default()
        })
    });
    let end = std::iter::once(EventKind::TurnEnded {
        outcome: TurnOutcome::Interrupted,
        error: None,
    });
    calls.chain(end)
}

pub(crate) async fn resume_programs(handle: &WorkspaceHandle) -> Result<()> {
    let database = handle.database()?;
    let remembered = database.call(|store| resume_threads(store)).await?;
    let chosen = chosen_threads(handle, &remembered)?;
    let keep: BTreeSet<ThreadId> = chosen.iter().map(|(id, _, _)| id.clone()).collect();
    if keep != remembered {
        database
            .call(move |store| set_resume_threads(store, &keep))
            .await?;
    }
    for (id, starting, work) in &chosen {
        if !*work {
            rest_program(handle, id, *starting).await?;
        }
    }
    for (id, starting, work) in &chosen {
        if *work {
            start_resumed(handle, id, *starting).await?;
        }
    }
    Ok(())
}

fn chosen_threads(
    handle: &WorkspaceHandle,
    remembered: &BTreeSet<ThreadId>,
) -> Result<Vec<(ThreadId, bool, bool)>> {
    handle.update(|workspace, _| {
        let mut chosen: Vec<_> = workspace
            .threads
            .iter()
            .filter_map(|(id, thread)| {
                let record = &thread.record;
                if record.archived_at.is_some() {
                    return None;
                }
                let starting = record.status == ThreadStatus::Starting;
                let resume = match record.status {
                    ThreadStatus::Active | ThreadStatus::Starting => true,
                    ThreadStatus::Idle | ThreadStatus::Stopping => remembered.contains(id),
                    ThreadStatus::Pending | ThreadStatus::Error => false,
                };
                resume.then(|| {
                    (
                        record.created_at,
                        id.clone(),
                        starting,
                        !workspace.queued(id).is_empty(),
                    )
                })
            })
            .collect();
        chosen.sort_by(|left, right| left.0.cmp(&right.0).then(left.1.cmp(&right.1)));
        chosen
            .into_iter()
            .map(|(_, id, starting, work)| (id, starting, work))
            .collect()
    })
}

async fn rest_program(handle: &WorkspaceHandle, id: &ThreadId, starting: bool) -> Result<()> {
    let ready = handle.read(|workspace, _| {
        workspace.threads.get(id).is_some_and(|thread| {
            let environment = thread
                .record
                .environment_id
                .as_ref()
                .and_then(|environment| workspace.environments.get(environment));
            environment.is_some_and(|environment| {
                environment.record.status == kg_domain::EnvironmentStatus::Ready
            })
        })
    })?;
    if !ready {
        crate::thread::resting::clear(handle, id).await?;
        if handle.read_thread(id, |thread| thread.record.status.running())? {
            note_unresumed(handle, id, starting).await?;
        }
        return Ok(());
    }
    let status = handle.read_thread(id, |thread| thread.record.status)?;
    if status != ThreadStatus::Idle {
        crate::thread::status::status(handle, id, ThreadStatus::Idle).await?;
    }
    handle.update(|workspace, cx| {
        if let Some(thread) = workspace.threads.get_mut(id)
            && !thread.resting
        {
            thread.resting = true;
            workspace.touch();
            cx.emit(crate::WorkspaceEvent::Changed);
        }
    })?;
    Ok(())
}

async fn start_resumed(handle: &WorkspaceHandle, id: &ThreadId, starting: bool) -> Result<()> {
    let result = crate::thread::start_again(handle, id.clone()).await;
    crate::thread::resting::clear(handle, id).await?;
    if result.is_err() {
        // Idle already has the stop, and maybe the screen, from the quit. Leave it.
        let failed = handle.update(|workspace, _| {
            let status = workspace.threads.get(id).map(|thread| thread.record.status);
            let live = matches!(workspace.shown(id), Some(crate::thread::Shown::Running(_)));
            !live && status.is_some_and(ThreadStatus::running)
        })?;
        if failed {
            note_unresumed(handle, id, starting).await?;
        }
    }
    Ok(())
}

async fn note_unresumed(handle: &WorkspaceHandle, id: &ThreadId, starting: bool) -> Result<()> {
    let mut record = handle.read_thread(id, |thread| thread.record.clone())?;
    let at = handle.time()?;
    let database = handle.database()?;
    let (record, end) = database
        .call(move |store| {
            let end = fail_left(store, &mut record, at, starting)?;
            Ok((record, end))
        })
        .await?;
    handle.update_thread(id, |thread| {
        thread.record = record;
    })?;
    handle.update(|workspace, cx| {
        workspace.touch();
        workspace.run_mut(id).end = Some(end);
        cx.emit(crate::WorkspaceEvent::Changed);
    })?;
    Ok(())
}

fn fail_left(
    store: &mut Store,
    record: &mut Thread,
    at: Timestamp,
    starting: bool,
) -> kg_store::Result<crate::end::End> {
    let (error, end) = if starting {
        (crate::end::STARTING, crate::end::End::Starting)
    } else {
        (crate::end::QUIT, crate::end::End::Quit)
    };
    record.status = ThreadStatus::Error;
    record.latest_attention_at = at;
    record.updated_at = at;
    let notice = parent_notice(store, record, error, starting)?;
    let own = [EventKind::Failed {
        error: Some(error.into()),
    }];
    store.recover_thread(record, at, own, notice)?;
    Ok(end)
}

fn close_left_environments(store: &mut Store) -> kg_store::Result<()> {
    let threads = store.all_threads()?;
    for project in store.projects()? {
        for mut environment in store.environments(&project.id)? {
            if matches!(
                environment.status,
                kg_domain::EnvironmentStatus::Creating | kg_domain::EnvironmentStatus::Provisioning
            ) {
                let used = threads
                    .iter()
                    .any(|thread| thread.environment_id.as_ref() == Some(&environment.id));
                environment.status = if environment.provider.managed() && !used {
                    kg_domain::EnvironmentStatus::Destroyed
                } else {
                    kg_domain::EnvironmentStatus::Error
                };
                store.put_environment(&environment)?;
            }
        }
    }
    Ok(())
}

// The notice a parent gets when a child fails at startup, if it has a live parent.
fn parent_notice(
    store: &Store,
    child: &Thread,
    error: &str,
    before_turn: bool,
) -> kg_store::Result<Option<(ThreadId, EventKind)>> {
    let text = crate::thread::child_notice(&child.title, Some(error), before_turn);
    notice_to_parent(store, child, text)
}

fn notice_to_parent(
    store: &Store,
    child: &Thread,
    text: String,
) -> kg_store::Result<Option<(ThreadId, EventKind)>> {
    let Some(parent_id) = &child.parent_thread_id else {
        return Ok(None);
    };
    let Some(parent) = store.thread(parent_id)? else {
        return Ok(None);
    };
    if parent.archived_at.is_some() {
        return Ok(None);
    }
    Ok(Some((
        parent_id.clone(),
        kg_domain::EventKind::Notice {
            severity: kg_domain::NoticeSeverity::Info,
            text,
        },
    )))
}
