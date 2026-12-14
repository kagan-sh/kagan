mod time;

use std::time::Duration;

use gpui_kit::{AsyncApp, Context, Task, WeakEntity};
use jiff::tz::TimeZone;
use kg_domain::{
    Automation, AutomationId, AutomationOp, AutomationTime, Clock, EnvironmentSpec,
    FAILED_RUNS_LIMIT, Link, OpError, OpResult, OptionChoice, ProjectId, Run, RunKind, ThreadId,
    ThreadOp, Timestamp, link_valid,
};

use crate::Requester;
use crate::host::database::{Database, Result};
use crate::thread::dispatch_thread;
use crate::workspace::{self, Workspace, id, missing, time};
use time::next_run;

const MINUTE_MS: i64 = 60_000;
const RETRY_MINUTES: u16 = 1;
const REASON_MAX: usize = 200;
pub(crate) const MAX_CONCURRENT_AUTOMATIONS: usize = 4;

pub(crate) fn watch(cx: &mut Context<Workspace>) -> Task<()> {
    cx.spawn(async move |this, cx| {
        loop {
            cx.background_executor().timer(Duration::from_secs(1)).await;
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
            every,
            daily,
            weekdays,
            cron,
            in_minutes,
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
                    every,
                    daily,
                    weekdays,
                    cron,
                    in_minutes,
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
            every,
            daily,
            weekdays,
            cron,
            in_minutes,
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
                    every,
                    daily,
                    weekdays,
                    cron,
                    in_minutes,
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

struct New {
    name: String,
    body: String,
    program: String,
    every: Option<u16>,
    daily: Option<Clock>,
    weekdays: Option<Clock>,
    cron: Option<String>,
    in_minutes: Option<u16>,
    environment: EnvironmentSpec,
    link: Link,
    options: Vec<OptionChoice>,
}

struct Change {
    name: Option<String>,
    text: Option<String>,
    program: Option<String>,
    every: Option<u16>,
    daily: Option<Clock>,
    weekdays: Option<Clock>,
    cron: Option<String>,
    in_minutes: Option<u16>,
    environment: Option<EnvironmentSpec>,
    link: Option<Link>,
    options: Option<Vec<OptionChoice>>,
}

impl Change {
    fn names_a_time(&self) -> bool {
        self.every.is_some()
            || self.daily.is_some()
            || self.weekdays.is_some()
            || self.cron.is_some()
            || self.in_minutes.is_some()
    }
}

// A page for a named project would silently fall back to another one, so the id is checked here.
async fn open(
    this: &WeakEntity<Workspace>,
    database: &Database,
    project_id: Option<ProjectId>,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    if let Some(project_id) = &project_id {
        let lookup = project_id.clone();
        database
            .call(move |store| store.project(&lookup))
            .await?
            .ok_or_else(|| missing("project", project_id))?;
    }
    this.update(cx, |_, cx| {
        cx.emit(crate::WorkspaceEvent::Automations(project_id));
        cx.notify();
    })
    .map_err(workspace::closed)?;
    Ok(OpResult::Done)
}

pub(crate) fn risky_options(op: &AutomationOp) -> bool {
    let options: &[OptionChoice] = match op {
        AutomationOp::Add { options, .. } => options,
        AutomationOp::Update { options, .. } => options.as_deref().unwrap_or_default(),
        _ => &[],
    };
    options
        .iter()
        .any(|choice| kg_domain::ModeRisk::of(&choice.value, &choice.value))
}

async fn approve_risky(
    requester: Option<Requester>,
    name: &str,
    options: &[OptionChoice],
    cx: &mut AsyncApp,
) -> Result<()> {
    let risky = options
        .iter()
        .find(|choice| kg_domain::ModeRisk::of(&choice.value, &choice.value));
    let (Some(choice), Some(requester)) = (risky, requester) else {
        return Ok(());
    };
    crate::workspace::approve(
        None,
        Some(requester),
        format!(
            "Allow the automation “{name}” to switch to “{}” when it runs?",
            choice.value
        ),
        "Allow",
        cx,
    )
    .await
}

async fn delete(
    database: &Database,
    id: AutomationId,
    confirmed: bool,
    requester: Option<Requester>,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let lookup = id.clone();
    let automation = database
        .call(move |store| store.automation(&lookup))
        .await?
        .ok_or_else(|| missing("automation", &id))?;
    if !confirmed || requester.is_some() {
        crate::workspace::approve(
            None,
            requester,
            format!("Delete the automation “{}”?", automation.name),
            "Delete",
            cx,
        )
        .await?;
    }
    let deleted = automation.id;
    database
        .call(move |store| store.delete_automation(&deleted))
        .await?;
    Ok(OpResult::Done)
}

async fn add(
    this: &WeakEntity<Workspace>,
    database: &Database,
    project_id: ProjectId,
    new: New,
    requester: Option<Requester>,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let lookup = project_id.clone();
    database
        .call(move |store| store.project(&lookup))
        .await?
        .ok_or_else(|| missing("project", &project_id))?;
    link_valid(new.link, &new.program, &new.options).map_err(OpError::Invalid)?;
    approve_risky(requester, new.name.trim(), &new.options, cx).await?;
    let now = time(this, cx)?;
    let when = time_of(
        new.every,
        new.daily,
        new.weekdays,
        new.cron.as_deref(),
        new.in_minutes,
        now,
    )?;
    let automation = Automation {
        id: AutomationId(id("auto")),
        project_id,
        name: new.name.trim().to_owned(),
        body: new.body,
        program: new.program.trim().to_owned(),
        link: new.link,
        options: new.options,
        environment: new.environment,
        next_at: Some(due(&when, now)?),
        time: when,
        paused: false,
        last_error: None,
        runs: Vec::new(),
        failing: false,
    };
    let saved = automation.clone();
    database
        .call(move |store| store.insert_automation(&saved))
        .await?;
    Ok(OpResult::Automation(automation))
}

async fn update(
    this: &WeakEntity<Workspace>,
    database: &Database,
    id: AutomationId,
    change: Change,
    requester: Option<Requester>,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let lookup = id.clone();
    let mut automation = database
        .call(move |store| store.automation(&lookup))
        .await?
        .ok_or_else(|| missing("automation", &id))?;
    let named_time = change.names_a_time();
    let replaces_options = change.options.is_some();
    let touches_run = change.text.is_some()
        || change.program.is_some()
        || change.environment.is_some()
        || change.link.is_some()
        || replaces_options;
    if let Some(name) = change.name {
        name.trim().clone_into(&mut automation.name);
    }
    if let Some(text) = change.text {
        automation.body = text;
    }
    if let Some(program) = change.program {
        program.trim().clone_into(&mut automation.program);
    }
    if let Some(environment) = change.environment {
        automation.environment = environment;
    }
    if let Some(link) = change.link {
        automation.link = link;
    }
    if let Some(options) = change.options {
        automation.options = options;
    }
    if named_time {
        let now = time(this, cx)?;
        let when = time_of(
            change.every,
            change.daily,
            change.weekdays,
            change.cron.as_deref(),
            change.in_minutes,
            now,
        )?;
        automation.next_at = Some(due(&when, now)?);
        automation.time = when;
    }
    link_valid(automation.link, &automation.program, &automation.options)
        .map_err(OpError::Invalid)?;
    if touches_run {
        approve_risky(requester, &automation.name, &automation.options, cx).await?;
    }
    let saved = automation.clone();
    database
        .call(move |store| store.update_automation(&saved))
        .await?;
    Ok(OpResult::Automation(automation))
}

async fn run_now(
    this: &WeakEntity<Workspace>,
    database: &Database,
    id: AutomationId,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let lookup = id.clone();
    let automation = database
        .call(move |store| store.automation(&lookup))
        .await?
        .ok_or_else(|| missing("automation", &id))?;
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
    let loaded = id.clone();
    let automation = database
        .call(move |store| store.automation(&loaded))
        .await?
        .ok_or_else(|| missing("automation", &id))?;
    Ok(OpResult::Automation(automation))
}

fn time_of(
    every: Option<u16>,
    daily: Option<Clock>,
    weekdays: Option<Clock>,
    cron: Option<&str>,
    in_minutes: Option<u16>,
    now: Timestamp,
) -> Result<AutomationTime> {
    AutomationTime::from_flags(every, daily, weekdays, cron, in_minutes, now)
        .map_err(OpError::Invalid)
}

fn due(when: &AutomationTime, now: Timestamp) -> Result<Timestamp> {
    next_run(when, now, &TimeZone::system())
        .ok_or_else(|| OpError::Invalid("this time never comes".into()))
}

async fn set_paused(
    database: &Database,
    id: AutomationId,
    paused: bool,
    at: Timestamp,
) -> Result<OpResult> {
    let lookup = id.clone();
    database
        .call(move |store| store.set_automation_paused(&lookup, paused, at))
        .await?;
    let loaded = id.clone();
    let automation = database
        .call(move |store| store.automation(&loaded))
        .await?
        .ok_or_else(|| missing("automation", &id))?;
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
            eprintln!("kg: could not read the automations: {error}");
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
    .map_err(workspace::closed)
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
    let started =
        cx.update(|app| crate::thread::run_with_options(&workspace, Box::new(run), None, app));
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
        report(dispatch_thread(this, database.clone(), op, None, cx).await);
    }
    report(remember(this, database, automation, &thread, kind, cx).await);
}

fn report<T>(result: Result<T>) {
    if let Err(error) = result {
        eprintln!("kg: an automation could not finish: {error}");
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
