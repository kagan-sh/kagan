use std::collections::BTreeSet;

use gpui::{AsyncApp, WeakEntity};
use kg_domain::{
    EventKind, OpResult, Thread, ThreadId, ThreadStatus, Timestamp, ToolCall, ToolStatus,
    TurnOutcome,
};
use serde_json::Value;

use crate::host::database::Result;
use crate::thread::interaction::clear_pending;
use crate::workspace::clock::{closed, now};
use kg_store::{OpenTurn, Store};

use crate::workspace::core::{Request, Workspace};

impl Workspace {
    pub(super) async fn sweep(this: &WeakEntity<Self>, cx: &mut AsyncApp) -> Result<OpResult> {
        let (changed, retirements, retiring) = crate::environment::sweep(this, cx).await?;
        let retired = !retiring.is_empty();
        for thread in retiring {
            crate::thread::halt::retire(this, &thread, cx).await?;
        }
        let cleaned = crate::thread::archive::sweep_archived(this, cx).await?;
        if changed || retired || cleaned {
            Self::refresh(this, cx).await?;
        }
        Self::remove(this, retirements, cx)?;
        Ok(OpResult::Done)
    }
    pub(super) async fn leftovers(this: &WeakEntity<Self>, cx: &mut AsyncApp) -> Result<OpResult> {
        let leftovers = crate::environment::leftovers(this, cx).await?;
        Self::remove(this, leftovers, cx)?;
        Ok(OpResult::Done)
    }
    pub(crate) fn remove(
        this: &WeakEntity<Self>,
        retirements: Vec<crate::environment::types::Retirement>,
        cx: &mut AsyncApp,
    ) -> Result<()> {
        for retirement in retirements {
            let environment = retirement.environment.clone();
            this.update(cx, |workspace, cx| {
                workspace.removing.insert(environment.id.clone());
                cx.spawn(async move |this, cx| {
                    crate::workspace::core::hold(&this, crate::workspace::core::Hold::Removal, cx)
                        .await;
                    let outcome = crate::environment::remove_folder(&this, retirement, cx).await;
                    let submitted = this
                        .update(cx, |workspace, _| {
                            workspace.submit(Request::RemovalDone {
                                environment,
                                outcome,
                            })
                        })
                        .map_err(closed);
                    if let Ok(submitted) = submitted
                        && let Err(error) = submitted.await
                    {
                        crate::log::error(format_args!(
                            "could not record a folder removal: {error}"
                        ));
                    }
                    if let Err(error) = Self::refresh(&this, cx).await {
                        crate::log::error(format_args!(
                            "could not refresh after a folder removal: {error}"
                        ));
                    }
                })
                .detach();
            })
            .map_err(closed)?;
        }
        Ok(())
    }
}
const RESUME_THREADS: &str = "resume-threads";

/// Threads a quit left running, so the next open starts them again. Not a preference.
pub(crate) fn resume_threads(store: &Store) -> kg_store::Result<BTreeSet<ThreadId>> {
    let Some(value) = store.setting(RESUME_THREADS)? else {
        return Ok(BTreeSet::new());
    };
    let Some(ids) = value.as_array() else {
        return Ok(BTreeSet::new());
    };
    Ok(ids
        .iter()
        .filter_map(|id| id.as_str().map(|id| ThreadId(id.to_owned())))
        .collect())
}

pub(crate) fn set_resume_threads(store: &Store, ids: &BTreeSet<ThreadId>) -> kg_store::Result<()> {
    let value = Value::Array(ids.iter().map(|id| Value::String(id.0.clone())).collect());
    store.set_setting(RESUME_THREADS, &value)
}

pub(crate) fn remember_resume(store: &Store, ids: &[ThreadId]) -> kg_store::Result<()> {
    let mut remembered = resume_threads(store)?;
    remembered.extend(ids.iter().cloned());
    set_resume_threads(store, &remembered)
}

pub(super) fn interrupted(store: &mut Store) -> kg_store::Result<()> {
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

pub(super) async fn resume_programs(this: &WeakEntity<Workspace>, cx: &mut AsyncApp) -> Result<()> {
    let database = crate::workspace::clock::database(this, cx)?;
    let remembered = database.call(|store| resume_threads(store)).await?;
    let chosen = this
        .update(cx, |workspace, cx| {
            threads_to_resume(workspace, &remembered, cx)
        })
        .map_err(closed)?;
    if chosen.is_empty() {
        if !remembered.is_empty() {
            database
                .call(|store| set_resume_threads(store, &BTreeSet::new()))
                .await?;
        }
        return Ok(());
    }
    let mut keep = remembered.clone();
    keep.extend(chosen.iter().map(|(id, _)| id.clone()));
    if keep != remembered {
        database
            .call(move |store| set_resume_threads(store, &keep))
            .await?;
    }
    for (id, starting) in &chosen {
        if crate::thread::start_again(this, id.clone(), cx)
            .await
            .is_err()
        {
            // Idle already has the stop, and maybe the screen, from the quit. Leave it.
            let failed = this
                .update(cx, |workspace, cx| {
                    let status = workspace
                        .threads
                        .get(id)
                        .map(|thread| thread.read(cx).record.status);
                    let live = matches!(
                        workspace.shown(id),
                        Some(crate::thread::state::Shown::Running(_))
                    );
                    !live && status.is_some_and(ThreadStatus::running)
                })
                .map_err(closed)?;
            if failed {
                note_unresumed(this, id, *starting, cx).await?;
            }
        }
    }
    database
        .call(|store| set_resume_threads(store, &BTreeSet::new()))
        .await
}

fn threads_to_resume(
    workspace: &Workspace,
    remembered: &BTreeSet<ThreadId>,
    cx: &gpui::App,
) -> Vec<(ThreadId, bool)> {
    let mut chosen: Vec<_> = workspace
        .threads
        .iter()
        .filter_map(|(id, thread)| {
            let record = &thread.read(cx).record;
            if record.archived_at.is_some() {
                return None;
            }
            let starting = record.status == ThreadStatus::Starting;
            let resume = match record.status {
                ThreadStatus::Active | ThreadStatus::Starting => true,
                ThreadStatus::Idle | ThreadStatus::Stopping => remembered.contains(id),
                ThreadStatus::Pending | ThreadStatus::Error => false,
            };
            resume.then(|| (record.created_at, id.clone(), starting))
        })
        .collect();
    chosen.sort_by(|left, right| left.0.cmp(&right.0).then(left.1.cmp(&right.1)));
    chosen
        .into_iter()
        .map(|(_, id, starting)| (id, starting))
        .collect()
}

async fn note_unresumed(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    starting: bool,
    cx: &mut AsyncApp,
) -> Result<()> {
    let thread = crate::thread::lookup::thread(this, id, cx)?;
    let mut record = thread.read_with(cx, |thread, _| thread.record.clone());
    let at = crate::workspace::clock::time(this, cx)?;
    let database = crate::workspace::clock::database(this, cx)?;
    let (record, end) = database
        .call(move |store| {
            let end = fail_left(store, &mut record, at, starting)?;
            Ok((record, end))
        })
        .await?;
    thread.update(cx, |thread, cx| {
        thread.record = record;
        cx.notify();
    });
    this.update(cx, |workspace, cx| {
        workspace.touch();
        workspace.run_mut(id).end = Some(end);
        cx.emit(crate::workspace::core::WorkspaceEvent::Changed);
        cx.notify();
    })
    .map_err(closed)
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
    let text = crate::thread::lookup::child_notice(&child.title, Some(error), before_turn);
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
