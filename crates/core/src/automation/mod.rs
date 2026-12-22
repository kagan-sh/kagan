mod edit;
mod time;

use std::time::Duration;

use gpui::{AsyncApp, Context, Task, WeakEntity};
use jiff::tz::TimeZone;
use kg_domain::{
    Automation, AutomationId, AutomationOp, FAILED_RUNS_LIMIT, OpError, OpResult, ProjectId, Run,
    RunKind, ThreadId, ThreadOp, Timestamp,
};

use crate::Requester;
use crate::common::closed;
use crate::host::database::{Database, Result};
use crate::thread::dispatch_thread;
use crate::workspace::{self, Workspace, time};
pub(crate) use edit::risky_options;
use edit::{Change, New, add, delete, load, set_paused, update};
use time::next_run;

const MINUTE_MS: i64 = 60_000;
const RETRY_MINUTES: u16 = 1;
const REASON_MAX: usize = 200;
pub(crate) const MAX_CONCURRENT_AUTOMATIONS: usize = 4;

pub(crate) fn watch(cx: &mut Context<Workspace>) -> Task<()> {
    cx.spawn(async move |this, cx| {
        let Ok(runtime) = workspace::runtime(&this, cx) else {
            return;
        };
        loop {
            runtime.timer(Duration::from_secs(1)).await;
            if tick(&this, cx).await.is_none() {
                break;
            }
        }
    })
}

pub(crate) async fn run(
    this: &WeakEntity<Workspace>,
    database: Database,
    op: AutomationOp,
    requester: Option<Requester>,
    cx: &mut AsyncApp,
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
                this,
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
                cx,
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
                this,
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
                cx,
            )
            .await?
        }
        AutomationOp::Run { id } => run_now(this, &database, id, cx).await?,
        AutomationOp::Pause { id } => set_paused(&database, id, true, time(this, cx)?).await?,
        AutomationOp::Resume { id } => set_paused(&database, id, false, time(this, cx)?).await?,
        AutomationOp::Delete { id, confirmed } => {
            delete(&database, id, confirmed, requester, cx).await?
        }
        AutomationOp::List { project_id } => {
            let rows = database
                .call(move |store| store.automations(project_id.as_ref()))
                .await?;
            OpResult::Automations(rows)
        }
        AutomationOp::Open { project_id } => open(this, &database, project_id, cx).await?,
    };
    if changes {
        Workspace::refresh(this, cx).await?;
    }
    Ok(result)
}

// A page for a named project would silently fall back to another one, so the id is checked here.
async fn open(
    this: &WeakEntity<Workspace>,
    database: &Database,
    project_id: Option<ProjectId>,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    if let Some(project_id) = &project_id {
        database.project(project_id).await?;
    }
    this.update(cx, |_, cx| {
        cx.emit(crate::WorkspaceEvent::Automations(project_id));
        cx.notify();
    })
    .map_err(closed)?;
    Ok(OpResult::Done)
}

async fn run_now(
    this: &WeakEntity<Workspace>,
    database: &Database,
    id: AutomationId,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let automation = load(database, &id).await?;
    if running(this, &automation, cx).unwrap_or(false) {
        return Err(OpError::Invalid(
            "the automation's last run is still going".into(),
        ));
    }
    if running_count(this, database, cx).await? >= MAX_CONCURRENT_AUTOMATIONS {
        return Err(OpError::Invalid(format!(
            "at most {MAX_CONCURRENT_AUTOMATIONS} automations can run at once"
        )));
    }
    let firing = automation.clone();
    let saved = database.clone();
    let this = this.clone();
    cx.spawn(async move |cx| fire(&this, &saved, &firing, RunKind::Manual, cx).await)
        .detach();
    let automation = load(database, &id).await?;
    Ok(OpResult::Automation(automation))
}

// `None` once the workspace is gone, which ends the watch loop. A store error is reported and
// the loop goes on, so one failed read does not stop every automation until kagan restarts.
async fn tick(this: &WeakEntity<Workspace>, cx: &mut AsyncApp) -> Option<()> {
    let database = workspace::database(this, cx).ok()?;
    let now = time(this, cx).ok()?;
    let due = match database.call(move |store| store.due_automations(now)).await {
        Ok(due) => due,
        Err(error) => {
            crate::log::error(format_args!("could not read the automations: {error}"));
            return Some(());
        }
    };
    let mut active = running_count(this, &database, cx).await.unwrap_or(0);
    for automation in due {
        if automation.failing {
            report(halt(this, &database, &automation, cx).await);
            continue;
        }
        if running(this, &automation, cx).unwrap_or(false) {
            continue;
        }
        if active >= MAX_CONCURRENT_AUTOMATIONS {
            break;
        }
        active += 1;
        fire(this, &database, &automation, RunKind::Scheduled, cx).await;
    }
    Some(())
}

// A run that keeps failing is not started again: the automation pauses, its row says why, and the
// activity log hears about it.
async fn halt(
    this: &WeakEntity<Workspace>,
    database: &Database,
    automation: &Automation,
    cx: &mut AsyncApp,
) -> Result<()> {
    let at = time(this, cx)?;
    let id = automation.id.clone();
    database
        .call(move |store| store.set_automation_paused(&id, true, at))
        .await?;
    Workspace::refresh(this, cx).await?;
    let reason = format!("{FAILED_RUNS_LIMIT} runs failed in a row");
    let name = automation.name.clone();
    this.update(cx, |_, cx| {
        cx.emit(crate::WorkspaceEvent::AutomationPaused(name, reason));
    })
    .map_err(closed)
}

fn running(
    this: &WeakEntity<Workspace>,
    automation: &Automation,
    cx: &mut AsyncApp,
) -> Option<bool> {
    this.update(cx, |workspace, cx| {
        automation
            .runs
            .last()
            .and_then(|run| workspace.threads.get(&run.thread_id))
            .is_some_and(|thread| thread.read(cx).running())
    })
    .ok()
}

async fn running_count(
    this: &WeakEntity<Workspace>,
    database: &Database,
    cx: &mut AsyncApp,
) -> Result<usize> {
    let all = database.call(|store| store.automations(None)).await?;
    Ok(all
        .iter()
        .filter(|automation| running(this, automation, cx).unwrap_or(false))
        .count())
}

async fn fire(
    this: &WeakEntity<Workspace>,
    database: &Database,
    automation: &Automation,
    kind: RunKind,
    cx: &mut AsyncApp,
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
    let Some(workspace) = this.upgrade() else {
        return;
    };
    let started = cx
        .update(|app| crate::thread::run_with_options(&workspace, Box::new(run), None, None, app));
    let result = started.await;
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
        report(failed_start(this, database, automation, kind, &reason, cx).await);
        return;
    };
    if matches!(&result, Ok(OpResult::Thread(record)) if record.status.live()) {
        let op = ThreadOp::Send {
            id: thread.clone(),
            text: Some(automation.body.clone()),
            file: None,
        };
        report(dispatch_thread(this, database.clone(), op, None, None, cx).await);
    }
    report(remember(this, database, automation, &thread, kind, cx).await);
}

fn report<T>(result: Result<T>) {
    if let Err(error) = result {
        crate::log::error(format_args!("an automation could not finish: {error}"));
    }
}

async fn remember(
    this: &WeakEntity<Workspace>,
    database: &Database,
    automation: &Automation,
    thread_id: &ThreadId,
    kind: RunKind,
    cx: &mut AsyncApp,
) -> Result<()> {
    let now = time(this, cx)?;
    let next = (kind == RunKind::Scheduled)
        .then(|| next_run(&automation.time, now, &TimeZone::system()))
        .flatten();
    let id = automation.id.clone();
    let thread_id = thread_id.clone();
    database
        .call(move |store| store.record_automation_run(&id, &thread_id, now, next, kind))
        .await?;
    Workspace::refresh(this, cx).await
}

// A start that never made a thread is kept on the automation. A scheduled run waits for its next
// time; a manual run leaves the time alone.
async fn failed_start(
    this: &WeakEntity<Workspace>,
    database: &Database,
    automation: &Automation,
    kind: RunKind,
    reason: &str,
    cx: &mut AsyncApp,
) -> Result<()> {
    let now = time(this, cx)?;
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
    Workspace::refresh(this, cx).await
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
