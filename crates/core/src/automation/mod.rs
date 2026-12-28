mod edit;
mod time;

use jiff::tz::TimeZone;
use kg_domain::{
    Automation, AutomationId, AutomationOp, FAILED_RUNS_LIMIT, OpError, OpResult, ProjectId, Run,
    RunKind, ThreadId, ThreadOp, Timestamp,
};

use crate::Requester;
use crate::host::database::{Database, Result};
use crate::thread::dispatch_thread;
use crate::workspace::WorkspaceHandle;
use edit::{Change, New, add, delete, load, set_paused, update};
pub(crate) use edit::{link_valid, risky_choices, risky_options};
pub(crate) use time::{next_run, time_flags};

const MINUTE_MS: i64 = 60_000;
const RETRY_MINUTES: u16 = 1;
const REASON_MAX: usize = 200;
pub(crate) const MAX_CONCURRENT_AUTOMATIONS: usize = 4;

pub(crate) async fn run(
    handle: &WorkspaceHandle,
    database: Database,
    op: AutomationOp,
    requester: Option<Requester>,
) -> Result<OpResult> {
    let changes = !matches!(op, AutomationOp::List { .. } | AutomationOp::Open { .. });
    let result = match op {
        AutomationOp::Add {
            name,
            body,
            project_id,
            program,
            time,
            environment,
            link,
            options,
        } => {
            add(
                handle,
                &database,
                project_id,
                New {
                    name,
                    body,
                    program,
                    when: time,
                    environment,
                    link,
                    options,
                },
                requester,
            )
            .await?
        }
        AutomationOp::Update {
            id,
            name,
            text,
            program,
            time,
            environment,
            link,
            options,
        } => {
            update(
                handle,
                &database,
                id,
                Change {
                    name,
                    text,
                    program,
                    when: time,
                    environment,
                    link,
                    options,
                },
                requester,
            )
            .await?
        }
        AutomationOp::Run { id } => run_now(handle, &database, id).await?,
        AutomationOp::Pause { id } => set_paused(&database, id, true, handle.time()?).await?,
        AutomationOp::Resume { id } => set_paused(&database, id, false, handle.time()?).await?,
        AutomationOp::Delete { id, confirmed } => {
            delete(handle, &database, id, confirmed, requester).await?
        }
        AutomationOp::List { project_id } => {
            let rows = database
                .call(move |store| store.automations(project_id.as_ref()))
                .await?;
            OpResult::Automations(rows)
        }
        AutomationOp::Open { project_id } => open(handle, &database, project_id).await?,
    };
    if changes {
        handle.changed()?;
    }
    Ok(result)
}

// A page for a named project would silently fall back to another one, so the id is checked here.
async fn open(
    handle: &WorkspaceHandle,
    database: &Database,
    project_id: Option<ProjectId>,
) -> Result<OpResult> {
    if let Some(project_id) = &project_id {
        database.project(project_id).await?;
    }
    handle.update(|_, cx| {
        cx.emit(crate::WorkspaceEvent::Automations(project_id));
    })?;
    Ok(OpResult::Done)
}

async fn run_now(
    handle: &WorkspaceHandle,
    database: &Database,
    id: AutomationId,
) -> Result<OpResult> {
    let automation = load(database, &id).await?;
    if running(handle, &automation).unwrap_or(false) {
        return Err(OpError::Invalid(
            "the automation's last run is still going".into(),
        ));
    }
    if running_count(handle, database).await? >= MAX_CONCURRENT_AUTOMATIONS {
        return Err(OpError::Invalid(format!(
            "at most {MAX_CONCURRENT_AUTOMATIONS} automations can run at once"
        )));
    }
    let saved = database.clone();
    handle
        .spawn(move |handle| async move {
            fire(&handle, &saved, &automation, RunKind::Manual).await;
        })
        .detach();
    let automation = load(database, &id).await?;
    Ok(OpResult::Automation(automation))
}

// `None` once the workspace is gone, which ends the watch loop. A store error is reported and
// the loop goes on, so one failed read does not stop every automation until kagan restarts.
pub(crate) async fn tick(handle: &WorkspaceHandle) -> Option<()> {
    let database = handle.database().ok()?;
    let now = handle.time().ok()?;
    let due = match database.call(move |store| store.due_automations(now)).await {
        Ok(due) => due,
        Err(error) => {
            crate::log::error(format_args!("could not read the automations: {error}"));
            return Some(());
        }
    };
    if due.is_empty() {
        return Some(());
    }
    let mut active = running_count(handle, &database).await.unwrap_or(0);
    for automation in due {
        if automation.failing {
            report(halt(handle, &database, &automation).await);
            continue;
        }
        if running(handle, &automation).unwrap_or(false) {
            continue;
        }
        if active >= MAX_CONCURRENT_AUTOMATIONS {
            break;
        }
        active += 1;
        fire(handle, &database, &automation, RunKind::Scheduled).await;
    }
    Some(())
}

// A run that keeps failing is not started again: the automation pauses, its row says why, and the
// activity log hears about it.
async fn halt(
    handle: &WorkspaceHandle,
    database: &Database,
    automation: &Automation,
) -> Result<()> {
    let at = handle.time()?;
    let id = automation.id.clone();
    database
        .call(move |store| store.set_automation_paused(&id, true, at))
        .await?;
    handle.changed()?;
    let reason = format!("{FAILED_RUNS_LIMIT} runs failed in a row");
    let name = automation.name.clone();
    handle.update(|_, cx| {
        cx.emit(crate::WorkspaceEvent::AutomationPaused(name, reason));
    })?;
    Ok(())
}

fn running(handle: &WorkspaceHandle, automation: &Automation) -> Option<bool> {
    handle
        .read(|workspace, _| {
            automation
                .runs
                .last()
                .and_then(|run| workspace.threads.get(&run.thread_id))
                .is_some_and(crate::Thread::running)
        })
        .ok()
}

async fn running_count(handle: &WorkspaceHandle, database: &Database) -> Result<usize> {
    let all = database.call(|store| store.automations(None)).await?;
    handle.read(|workspace, _| {
        all.iter()
            .filter(|automation| {
                automation
                    .runs
                    .last()
                    .and_then(|run| workspace.threads.get(&run.thread_id))
                    .is_some_and(crate::Thread::running)
            })
            .count()
    })
}

async fn fire(
    handle: &WorkspaceHandle,
    database: &Database,
    automation: &Automation,
    kind: RunKind,
) {
    let run = Run {
        link: automation.link,
        project_id: automation.project_id.clone(),
        program: automation.program.clone(),
        title: Some(automation.name.clone()),
        environment: automation.environment.clone(),
        visibility: None,
        parent_thread_id: None,
        quiet: false,
        lifecycle_owner_thread_id: None,
        options: automation.options.clone(),
        prompt: None,
        prompt_file: None,
        metadata: None,
    };
    let reserved = handle
        .update(|workspace, _| workspace.reserve_preparing(&run.project_id))
        .and_then(|result| result);
    let result = match reserved {
        Ok(()) => crate::thread::run_with_options(handle, Box::new(run), None, None).await,
        Err(error) => Err(error),
    };
    let named = match &result {
        Ok(OpResult::Thread(record)) => Some(record.id.clone()),
        _ => None,
    };

    let saved = match &named {
        Some(id) => thread_saved(database, id).await.unwrap_or_else(|error| {
            report::<()>(Err(error));
            false
        }),
        None => false,
    };
    let Some(thread) = named.filter(|_| saved) else {
        let reason = match &result {
            Err(error) => error.to_string(),
            Ok(_) => "the thread was not saved".into(),
        };
        report(failed_start(handle, database, automation, kind, &reason).await);
        return;
    };
    if matches!(&result, Ok(OpResult::Thread(record)) if record.status.live()) {
        let op = ThreadOp::Send {
            id: thread.clone(),
            text: Some(automation.body.clone()),
            file: None,
        };
        report(dispatch_thread(handle, database.clone(), op, None, None).await);
    }
    report(remember(handle, database, automation, &thread, kind).await);
}

fn report<T>(result: Result<T>) {
    if let Err(error) = result {
        crate::log::error(format_args!("an automation could not finish: {error}"));
    }
}

async fn remember(
    handle: &WorkspaceHandle,
    database: &Database,
    automation: &Automation,
    thread_id: &ThreadId,
    kind: RunKind,
) -> Result<()> {
    let now = handle.time()?;
    let next = (kind == RunKind::Scheduled)
        .then(|| next_run(&automation.time, now, &TimeZone::system()))
        .flatten();
    let id = automation.id.clone();
    let thread_id = thread_id.clone();
    database
        .call(move |store| store.record_automation_run(&id, &thread_id, now, next, kind))
        .await?;
    handle.changed()
}

// A start that never made a thread is kept on the automation. A scheduled run waits for its next
// time; a manual run leaves the time alone.
async fn failed_start(
    handle: &WorkspaceHandle,
    database: &Database,
    automation: &Automation,
    kind: RunKind,
    reason: &str,
) -> Result<()> {
    let now = handle.time()?;
    let reason = one_line(reason);
    let id = automation.id.clone();
    if kind == RunKind::Manual {
        database
            .call(move |store| store.fail_automation(&id, &reason))
            .await?;
    } else {
        let next = next_run(&automation.time, now, &TimeZone::system())
            .unwrap_or(Timestamp(now.0.saturating_add(
                i64::from(RETRY_MINUTES).saturating_mul(MINUTE_MS),
            )));
        database
            .call(move |store| store.postpone_automation(&id, next, &reason))
            .await?;
    }
    handle.changed()
}

async fn thread_saved(database: &Database, id: &ThreadId) -> Result<bool> {
    let lookup = id.clone();
    Ok(database
        .call(move |store| store.thread(&lookup))
        .await?
        .is_some())
}

// The reason is shown on one row, so only its first line, cut to a short length, is kept.
pub(crate) fn one_line(reason: &str) -> String {
    reason
        .lines()
        .next()
        .unwrap_or_default()
        .chars()
        .take(REASON_MAX)
        .collect()
}
