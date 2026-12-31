mod acp;
pub(crate) mod agent;
pub(crate) mod archive;
mod conversation;
mod details;
pub(crate) mod extra;
mod files;
mod fork;
mod interaction;
pub(crate) mod notify;
mod options;
mod parent;
mod program;
pub(crate) mod queue;
mod read;
pub(crate) mod resting;
mod run;
mod search;
mod send;
pub(crate) mod terminal;
pub(crate) mod turn_state;

pub(crate) use agent::note_with;
pub(crate) use archive::sweep_archived;

#[cfg(test)]
pub(crate) use acp::command::resolve_acp;
#[cfg(test)]
pub(crate) use fork::release_edit;
pub(crate) use halt::{retire, stop};
pub(crate) use interaction::{Ask, answer, cancel, clear_pending};
pub(crate) use options::choose as choose_options;
#[cfg(test)]
pub(crate) use program::ResolveError;
pub(crate) use program::{AcpForwardedOptions, resolve_program};
pub(crate) use read::{wait, wait_event};
pub(crate) use run::{PreparedRun, clean_title, commit as commit_run};
pub(crate) use run_state::{Extras, Run, Shown, StopReason, Watch};
pub(crate) use search::search;
pub(crate) use send::type_text;
pub(crate) use start::start_again;
pub(crate) use terminal::exited;
#[cfg(test)]
pub(crate) use terminal::remember;

#[cfg(any(test, feature = "test"))]
pub(crate) use acp::fake;
use kg_domain::{
    EnvironmentProvider, MessageOrigin, OpError, OpResult, PluginId, ProjectId, ProjectKind,
    Run as RunOp, ThreadId, ThreadOp,
};

use crate::Requester;
use crate::common::missing;
use crate::host::database::{Database, Result};
use crate::runtime::RuntimeTask;
use crate::workspace::WorkspaceHandle;

use send::terminal_op;

use archive::{archive, delete, delete_archived, delete_archived_many, unarchive};

async fn wake_shown_now(handle: &WorkspaceHandle, id: &ThreadId) -> Result<()> {
    if resting::is_resting(handle, id)? {
        let _order = send::wake_ready(handle, id).await?;
        Ok(())
    } else {
        resting::wake(handle, id).await.map(|_| ())
    }
}

impl WorkspaceHandle {
    pub fn wake_shown(&self, id: &ThreadId) -> RuntimeTask<Result<()>> {
        let id = id.clone();
        let (done, waiting) = tokio::sync::oneshot::channel();
        self.spawn(move |handle| async move {
            let _ = done.send(wake_shown_now(&handle, &id).await);
        })
        .detach();
        self.spawn(move |_| async move {
            waiting
                .await
                .map_err(|_| crate::common::closed("workspace closed"))?
        })
    }
}

// The thread reads that wait for something to happen: an event, a turn's end, an edit, or a continue.
pub(crate) fn blocking(
    handle: &WorkspaceHandle,
    op: ThreadOp,
    requester: Option<Requester>,
) -> RuntimeTask<Result<OpResult>> {
    match op {
        ThreadOp::WaitEvent {
            id,
            kind,
            after_seq,
            timeout_ms,
        } => wait_event(handle, id, &kind, after_seq, timeout_ms),
        ThreadOp::Wait { id, timeout_ms } => wait(handle, id, timeout_ms),
        ThreadOp::EditSent { id, seq, text } => handle.spawn(move |handle| async move {
            fork::edit_sent(&handle, id, seq, text, requester).await
        }),
        ThreadOp::Continue { id, after, title } => handle.spawn(move |handle| async move {
            fork::continue_in_new(&handle, id, after, title).await
        }),
        _ => RuntimeTask::ready(Err(OpError::Invalid("this operation does not wait".into()))),
    }
}

// Sets the agent options and sends the first prompt before returning, so neither can race.
pub(crate) fn run_with_options(
    handle: &WorkspaceHandle,
    run: Box<RunOp>,
    requester: Option<Requester>,
    origin: Option<MessageOrigin>,
) -> RuntimeTask<Result<OpResult>> {
    let options = run.options.clone();
    let prompt = run.prompt.clone();
    let started = run::start(handle, *run);
    handle.spawn(move |handle| async move {
        let (thread, result) = started.await;
        let result = result?;
        if let Some(id) = &thread {
            if !options.is_empty() {
                choose_options(&handle, id, &options, requester, origin.clone()).await?;
            }
            if let Some(text) = &prompt {
                acp::prompt(&handle, id, text, Vec::new(), origin).await?;
            }
        }
        Ok(result)
    })
}

async fn set_notify(
    handle: &WorkspaceHandle,
    database: Database,
    id: ThreadId,
    level: kg_domain::ThreadNotify,
) -> Result<OpResult> {
    database
        .call(move |store| store.set_notify(&id, level))
        .await?;
    handle.refresh().await?;
    Ok(OpResult::Done)
}

async fn set_pinned(
    handle: &WorkspaceHandle,
    database: Database,
    id: ThreadId,
    pinned: bool,
) -> Result<OpResult> {
    database
        .call(move |store| store.set_pinned(&id, pinned))
        .await?;
    handle.refresh().await?;
    Ok(OpResult::Done)
}

async fn mark_read(handle: &WorkspaceHandle, database: Database, id: ThreadId) -> Result<OpResult> {
    let at = handle.time()?;
    let lookup = id.clone();
    database
        .call(move |store| store.mark_read(&lookup, at))
        .await?;
    handle.hold(crate::workspace::Hold::Read).await;
    handle.update(|workspace, _| {
        if let Some(thread) = workspace.threads.get_mut(&id) {
            thread.record.last_read_at = Some(at);
            thread.record.mark = kg_domain::ThreadMark::None;
        }
        workspace.touch();
    })?;
    handle.changed()?;
    Ok(OpResult::Done)
}

async fn set_metadata(
    handle: &WorkspaceHandle,
    database: Database,
    id: ThreadId,
    plugin_id: PluginId,
    value: serde_json::Value,
) -> Result<OpResult> {
    handle.thread(&id)?;
    database
        .call(move |store| store.set_thread_metadata(&id, &plugin_id, &value))
        .await?;
    handle.changed()?;
    Ok(OpResult::Done)
}

#[expect(
    clippy::cognitive_complexity,
    clippy::too_many_lines,
    reason = "one arm per ThreadOp variant; the router is a flat table"
)]
pub(crate) async fn dispatch_thread(
    handle: &WorkspaceHandle,
    database: Database,
    op: ThreadOp,
    requester: Option<Requester>,
    origin: Option<MessageOrigin>,
) -> Result<OpResult> {
    match op {
        ThreadOp::Run(_)
        | ThreadOp::Wait { .. }
        | ThreadOp::WaitEvent { .. }
        | ThreadOp::EditSent { .. }
        | ThreadOp::Continue { .. }
        | ThreadOp::Search { .. } => Err(OpError::Invalid(
            "this operation must use Workspace::dispatch".into(),
        )),
        ThreadOp::Stop { id } => {
            if resting::is_resting(handle, &id)? {
                resting::clear(handle, &id).await?;
            }
            stop(handle, &id).await?;
            Ok(OpResult::Done)
        }
        op @ (ThreadOp::Input { .. }
        | ThreadOp::Resize { .. }
        | ThreadOp::Screen { .. }
        | ThreadOp::Scroll { .. }
        | ThreadOp::Select { .. }
        | ThreadOp::Copy { .. }
        | ThreadOp::Paste { .. }
        | ThreadOp::Report { .. }) => terminal_op(handle, op, origin).await,
        ThreadOp::Send { id, text, file } => {
            if file.is_some() {
                return Err(OpError::Invalid("send the text, not a path".into()));
            }
            let Some(text) = text else {
                return Err(OpError::Invalid("pass the text or --file".into()));
            };
            type_text(handle, &id, &text, origin).await
        }
        ThreadOp::SendIfIdle {
            id,
            text,
            queue_if_busy,
        } => send::send_if_idle(handle, &id, &text, queue_if_busy, origin).await,
        ThreadOp::Steer {
            id,
            text,
            message,
            attachments,
        } => send::steer(handle, &id, text, attachments, message).await,
        ThreadOp::Queue { id } => queue::list(handle, &id),
        ThreadOp::EditQueued { id, message, text } => queue::edit(handle, &id, message, text).await,
        ThreadOp::Unqueue { id, message } => queue::remove(handle, &id, message).await,
        ThreadOp::Cancel { id } => acp::cancel(handle, &id).await,
        ThreadOp::Option { id, option, value } => {
            acp::option(handle, &id, &option, &value, requester, origin).await
        }
        ThreadOp::Turn(op) => terminal::turn_hook(handle, op).await,
        ThreadOp::Terminal(op) => extra::run(handle, op).await,
        ThreadOp::Details { id } => {
            let (cache, runtime) = handle.update(|w, _| (w.diffs.clone(), w.runtime.clone()))?;
            details::read(database, cache, id, &runtime).await
        }
        ThreadOp::Links { id } => extra::links(handle, id).await,
        ThreadOp::Archive { id } => archive(handle, database, id).await,
        ThreadOp::Unarchive { id } => unarchive(handle, database, id).await,
        ThreadOp::Delete {
            id,
            approval_thread_id,
        } => delete(handle, database, id, approval_thread_id, requester).await,
        ThreadOp::DeleteArchived => delete_archived(handle, database, requester).await,
        ThreadOp::DeleteArchivedMany { ids } => {
            delete_archived_many(handle, database, ids, requester).await
        }
        ThreadOp::Notify { id, level } => set_notify(handle, database, id, level).await,
        ThreadOp::SetPinned { id, pinned } => set_pinned(handle, database, id, pinned).await,
        ThreadOp::Rename { id, title } => rename(handle, database, id, title, true).await,
        ThreadOp::Move { id, project_id } => move_thread(handle, database, id, project_id).await,
        ThreadOp::SetParent {
            id,
            parent_thread_id,
        } => parent::set_parent(handle, database, id, parent_thread_id).await,
        ThreadOp::Ask {
            id,
            title,
            options,
            describe,
            other,
            fields,
        } => {
            let ask = Ask {
                id,
                title,
                options,
                describe,
                other,
                fields,
            };
            interaction::ask(handle, ask, requester).await
        }
        ThreadOp::MarkRead { id } => mark_read(handle, database, id).await,
        ThreadOp::SetMetadata {
            id,
            plugin_id,
            value,
        } => set_metadata(handle, database, id, plugin_id, value).await,
        ThreadOp::StartAgain { id } => {
            let _gate = resting::gate(handle, &id).await?;
            let result = start_again(handle, id.clone()).await;
            resting::clear(handle, &id).await?;
            result
        }
        ThreadOp::Wake { thread_id } => {
            wake_shown_now(handle, &thread_id).await?;
            Ok(OpResult::Done)
        }
        ThreadOp::Get { id } => read::get(handle, &id),
        ThreadOp::List {
            project_id,
            archived,
            limit,
            before,
        } => read::list(database, project_id, archived, limit, before).await,
        ThreadOp::Metadata { id, plugin_id } => {
            read::metadata(handle, database, id, plugin_id).await
        }
        ThreadOp::Events {
            id,
            after_seq,
            before_seq,
            limit,
            order,
            kind,
            all,
        } => {
            let log = read::Log {
                after_seq,
                before_seq,
                limit,
                order,
                kind,
                all,
            };
            read::events(handle, database, id, log).await
        }
        ThreadOp::Tools { id } => crate::skill::tools(handle, &id).await,
        ThreadOp::Files { id } => files::files(database, id, &handle.runtime()?).await,
        ThreadOp::CallTool { id, name, input } => read::call_tool(handle, id, name, input).await,
        ThreadOp::Interactions { id } => read::interactions(handle, database, id).await,
    }
}

pub(crate) async fn rename_once(
    handle: &WorkspaceHandle,
    id: ThreadId,
    title: String,
) -> Result<OpResult> {
    let database = handle.database()?;
    rename(handle, database, id, title, false).await
}

async fn rename(
    handle: &WorkspaceHandle,
    database: Database,
    id: ThreadId,
    title: String,
    force: bool,
) -> Result<OpResult> {
    let title = clean_title(&title)?;
    let stored = id.clone();
    let wrote = database
        .call(move |store| {
            if force {
                store.set_title(&stored, &title)?;
                Ok(true)
            } else {
                store.set_title_once(&stored, &title)
            }
        })
        .await?;
    if !wrote {
        return Err(OpError::Invalid(
            "the title is kept; rename it in the window".into(),
        ));
    }
    handle.refresh().await?;
    Ok(OpResult::Thread(database.thread(&id).await?))
}

async fn move_thread(
    handle: &WorkspaceHandle,
    database: Database,
    id: ThreadId,
    project_id: ProjectId,
) -> Result<OpResult> {
    let at = handle.time()?;
    let lookup_id = id.clone();
    let lookup_project = project_id.clone();
    let (record, source, target, folder) = database
        .call(move |store| {
            let record = store.thread(&lookup_id)?;
            let target = store.project(&lookup_project)?;
            let source = match &record {
                Some(record) => store.project(&record.project_id)?,
                None => None,
            };
            let folder = match &record {
                Some(record) => match &record.environment_id {
                    Some(environment) => store.environment(environment)?,
                    None => None,
                },
                None => None,
            };
            Ok((record, source, target, folder))
        })
        .await?;
    let record = record.ok_or_else(|| missing("thread", &id))?;
    handle.refuse_removing_project(&record.project_id)?;
    handle.refuse_removing_project(&project_id)?;
    if record.project_id == project_id {
        return Err(OpError::Invalid(
            "the thread is already in that project".into(),
        ));
    }
    let target = target.ok_or_else(|| missing("project", &project_id))?;
    let from_personal = source.is_some_and(|project| project.kind == ProjectKind::Personal)
        && target.kind == ProjectKind::Standard;
    let transfer = match &folder {
        Some(folder) if from_personal && folder.provider == EnvironmentProvider::Personal => {
            let path = folder.path.clone();
            !handle
                .runtime()?
                .spawn_blocking(move || crate::host::git::is_repository(&path))
                .await
        }
        Some(folder)
            if target.kind == ProjectKind::Standard
                && folder.provider == EnvironmentProvider::Project =>
        {
            let paths = [folder.path.clone(), target.path.clone()];
            handle
                .runtime()?
                .spawn_blocking(move || {
                    paths
                        .iter()
                        .any(|path| crate::host::git::is_repository(path))
                })
                .await
        }
        _ => false,
    };
    if transfer {
        let path = target.path.clone();
        let path = handle
            .runtime()?
            .spawn_blocking(move || dunce::canonicalize(path))
            .await?;
        if handle.read_thread(&id, crate::Thread::running)? {
            stop(handle, &id).await?;
        }
        let (folder, _) = crate::environment::commit(
            &database,
            &target,
            crate::environment::Prepared::Checkout(path),
        )
        .await?;
        let (stored_id, stored_project) = (id.clone(), project_id);
        database
            .call(move |store| {
                store.set_thread_project_and_environment(
                    &stored_id,
                    &stored_project,
                    &folder.id,
                    at,
                )
            })
            .await?;
        handle.refresh().await?;
        return Ok(OpResult::Thread(database.thread(&id).await?));
    }
    let (stored_id, stored_project) = (id.clone(), project_id);
    database
        .call(move |store| store.set_thread_project(&stored_id, &stored_project, at))
        .await?;
    handle.refresh().await?;
    Ok(OpResult::Thread(database.thread(&id).await?))
}

pub(crate) fn child_notice(title: &str, error: Option<&str>, before_turn: bool) -> String {
    let because = error.map_or_default(|error| format!(": {error}"));
    if before_turn {
        format!("Child thread \"{title}\" failed before its first turn{because}.")
    } else {
        format!("Child thread \"{title}\" failed{because}.")
    }
}

mod start {
    use kg_domain::{EnvironmentStatus, Link, OpError, OpResult, ThreadId, ThreadStatus};

    use crate::host::database::Result;
    use crate::workspace::WorkspaceHandle;

    use super::conversation::Start;
    use super::run_state::Shown;
    use super::status::status;
    use super::{acp, terminal};

    pub(crate) async fn start_program(
        handle: &WorkspaceHandle,
        id: &ThreadId,
        start: Start,
        stops: u64,
        pinned: Vec<String>,
    ) -> Result<()> {
        if handle.link(id)? == Link::Acp {
            return acp::start(handle, id, start, acp::Open::Stored, pinned).await;
        }
        let _ = pinned;
        terminal::start(handle, id, start, stops).await
    }

    pub(crate) async fn start_again(handle: &WorkspaceHandle, id: ThreadId) -> Result<OpResult> {
        let record = handle.read_thread(&id, |thread| thread.record.clone())?;
        handle.refuse_removing_project(&record.project_id)?;
        if record.archived_at.is_some() {
            return Err(OpError::Invalid(
                "restore the thread before starting it again".into(),
            ));
        }
        let blocked = program_is_live(handle, &id);
        if blocked {
            return Err(OpError::Invalid("the program is still running".into()));
        }
        let stops = super::halt::stops(handle, &id)?;
        let database = handle.database()?;
        let folder = record.environment_id.clone();
        let ready = match folder {
            Some(folder) => database
                .call(move |store| store.environment(&folder))
                .await?
                .is_some_and(|environment| environment.status == EnvironmentStatus::Ready),
            None => false,
        };
        if !ready {
            return Err(OpError::Invalid(
                "its folder is not ready; restore it with kg environment restore first".into(),
            ));
        }
        if super::halt::stops(handle, &id)? != stops {
            return Err(OpError::Failed(
                "the agent was stopped while starting".into(),
            ));
        }
        status(handle, &id, ThreadStatus::Starting).await?;
        handle.hold(crate::workspace::Hold::Restart).await;
        start_program(handle, &id, Start::Again, stops, Vec::new()).await?;
        Ok(OpResult::Thread(
            handle.read_thread(&id, |thread| thread.record.clone())?,
        ))
    }

    fn program_is_live(handle: &WorkspaceHandle, id: &ThreadId) -> bool {
        let (running, acp, has_shown, status) = handle
            .read(|workspace, _| {
                let shown = workspace.shown(id);
                (
                    matches!(shown, Some(Shown::Running(_))),
                    workspace.runs.get(id).is_some_and(|run| run.acp.is_some()),
                    shown.is_some(),
                    workspace.threads.get(id).map(|thread| thread.record.status),
                )
            })
            .unwrap_or((false, false, false, None));
        running || acp || (status.is_some_and(ThreadStatus::running) && has_shown)
    }
}

mod halt {
    use kg_domain::{EventKind, ThreadId, ThreadStatus, TurnOutcome};

    use crate::host::database::Result;
    use crate::workspace::WorkspaceHandle;

    use super::run_state::{Run, Shown, StopReason};
    use super::status::{settle, status};

    pub(crate) async fn stop(handle: &WorkspaceHandle, id: &ThreadId) -> Result<()> {
        handle.update(|workspace, _| workspace.run_mut(id).stops += 1)?;
        end(handle, id).await
    }

    pub(super) fn stops(handle: &WorkspaceHandle, id: &ThreadId) -> Result<u64> {
        handle.update(|workspace, _| workspace.run_mut(id).stops)
    }

    pub(super) async fn end(handle: &WorkspaceHandle, id: &ThreadId) -> Result<()> {
        let (running, starting, turn_open) = handle.read_thread(id, |thread| {
            (
                thread.running(),
                thread.record.status == ThreadStatus::Starting,
                thread.turn.open(),
            )
        })?;
        settle(handle, id).await?;
        if !running {
            return Ok(());
        }
        if starting {
            handle.update(|workspace, _| {
                request_stop(workspace, id);
            })?;
            flush_acp(handle, id).await;
            close_open_turn(handle, id, turn_open).await?;
            return status(handle, id, ThreadStatus::Idle).await;
        }
        let ending = handle.update(|workspace, _| request_stop(workspace, id))?;
        if ending {
            let acp = handle.link(id)? == kg_domain::Link::Acp;
            if acp {
                let reason = handle
                    .update(|workspace, _| {
                        workspace
                            .runs
                            .get_mut(id)
                            .and_then(|run| run.stopping.take())
                    })?
                    .unwrap_or(StopReason::Stop);
                flush_acp(handle, id).await;
                crate::thread::finish::ended(handle, id.clone(), super::finish::stopped(reason))
                    .await?;
                return Ok(());
            }
            return status(handle, id, ThreadStatus::Stopping).await;
        }
        close_open_turn(handle, id, turn_open).await?;
        handle
            .events(id.clone(), vec![EventKind::Stopped, EventKind::Idle])
            .await?;
        status(handle, id, ThreadStatus::Idle).await
    }

    async fn close_open_turn(handle: &WorkspaceHandle, id: &ThreadId, open: bool) -> Result<()> {
        if !open {
            return Ok(());
        }
        let quit = handle.update(|workspace, _| {
            workspace.watch.wake();
            workspace.runs.get(id).and_then(|run| run.stopping) == Some(StopReason::Quit)
        })?;
        let now = handle.runtime()?.now();
        handle.update_thread(id, |thread| {
            thread
                .turn
                .apply(crate::thread::turn_state::Signal::Ended, now)
        })?;
        if quit {
            return Ok(());
        }
        handle
            .events(
                id.clone(),
                vec![EventKind::TurnEnded {
                    outcome: TurnOutcome::Interrupted,
                    error: None,
                }],
            )
            .await
    }

    pub(crate) async fn retire(handle: &WorkspaceHandle, id: &ThreadId) -> Result<()> {
        stop(handle, id).await
    }

    pub(crate) fn request_stop(workspace: &mut crate::Workspace, id: &ThreadId) -> bool {
        let Some(run) = workspace.runs.get_mut(id) else {
            return false;
        };
        if !release(run) {
            return false;
        }
        run.stopping.get_or_insert(StopReason::Stop);
        true
    }

    pub(crate) async fn flush_acp(handle: &WorkspaceHandle, id: &ThreadId) {
        let status = handle.update(|workspace, _| {
            workspace
                .runs
                .get(id)
                .and_then(|run| run.chunk_status.clone())
        });
        if let Ok(Some(status)) = status {
            let _ = status.flush().await;
        }
        let _ = handle.update(|workspace, _| {
            if let Some(run) = workspace.runs.get_mut(id) {
                run.acp_task = None;
                run.chunk_status = None;
            }
        });
    }

    fn release(run: &mut Run) -> bool {
        if run.acp.take().is_some() {
            return true;
        }
        let Some(Shown::Running(terminal)) = &run.shown else {
            return false;
        };
        terminal.stop();
        true
    }
}

pub(crate) mod finish {
    use kg_domain::{EventKind, OpResult, ThreadId, ThreadStatus, TurnOutcome};

    use kg_terminal::Exit;

    use crate::host::database::Result;
    use crate::thread::StopReason;
    use crate::thread::status::{settle, status};
    use crate::thread::terminal::done;
    use crate::thread::turn_state::Signal;
    use crate::workspace::WorkspaceHandle;

    pub(crate) fn stopped(reason: StopReason) -> End {
        End {
            turn: (reason != StopReason::Quit).then_some((TurnOutcome::Interrupted, None)),
            events: vec![EventKind::Stopped, EventKind::Idle],
            status: ThreadStatus::Idle,
        }
    }

    pub(crate) struct End {
        pub(crate) turn: Option<(TurnOutcome, Option<String>)>,
        pub(crate) events: Vec<EventKind>,
        pub(crate) status: ThreadStatus,
    }

    pub(crate) async fn ended(
        handle: &WorkspaceHandle,
        id: ThreadId,
        end: End,
    ) -> Result<OpResult> {
        let Ok((current, turn_open)) =
            handle.read_thread(&id, |thread| (thread.record.status, thread.turn.open()))
        else {
            return Ok(OpResult::Done);
        };
        if !matches!(
            current,
            ThreadStatus::Starting | ThreadStatus::Active | ThreadStatus::Stopping
        ) {
            return Ok(OpResult::Done);
        }
        let now = handle.runtime()?.now();
        handle.update_thread(&id, |thread| thread.turn.apply(Signal::Ended, now))?;
        handle.wake_watch()?;
        settle(handle, &id).await?;
        let mut kinds = end.events;
        if turn_open && let Some((outcome, error)) = end.turn {
            kinds.insert(0, EventKind::TurnEnded { outcome, error });
        }
        handle.events(id.clone(), kinds).await?;
        status(handle, &id, end.status).await?;
        if end.status == ThreadStatus::Idle {
            done(handle, &id).await?;
        }
        Ok(OpResult::Done)
    }

    pub(crate) fn exit_end(exit: Option<Exit>, reason: Option<String>) -> End {
        let Some(exit) = exit else {
            let error = reason.unwrap_or_else(|| "the program ended without an exit code".into());
            return End {
                turn: Some((TurnOutcome::Failed, Some(error.clone()))),
                events: vec![EventKind::Failed { error: Some(error) }],
                status: ThreadStatus::Error,
            };
        };
        let (code, signal) = match exit {
            Exit::Code(code) => (Some(code), None),
            Exit::Signal(signal) => (None, Some(signal)),
        };
        let exited = EventKind::Exited { code, signal };
        if exit == Exit::Code(0) && reason.is_none() {
            return End {
                turn: Some((TurnOutcome::Completed, None)),
                events: vec![exited, EventKind::Idle],
                status: ThreadStatus::Idle,
            };
        }
        let default = match exit {
            Exit::Code(code) => format!("the program exited with code {code}"),
            Exit::Signal(signal) => format!("the program was ended by signal {signal}"),
        };
        let error = match reason {
            Some(reason) => format!("{default}\n{reason}"),
            None => default,
        };
        End {
            turn: Some((TurnOutcome::Failed, Some(error.clone()))),
            events: vec![exited, EventKind::Failed { error: Some(error) }],
            status: ThreadStatus::Error,
        }
    }
}

pub(crate) mod status {
    use kg_domain::{OpError, ThreadId, ThreadStatus};

    use crate::host::database::Result;
    use crate::workspace::WorkspaceHandle;

    use super::interaction::{clear_interactions, take_thread_replies};

    pub(crate) async fn status(
        handle: &WorkspaceHandle,
        id: &ThreadId,
        status: ThreadStatus,
    ) -> Result<()> {
        let at = handle.time()?;
        let record = handle.update_thread(id, |thread| {
            if status == ThreadStatus::Error && thread.record.status.live() {
                thread.record.latest_attention_at = at;
            }
            thread.record.status = status;
            thread.record.updated_at = at;
            thread.record.clone()
        })?;
        handle.update(|workspace, _| workspace.touch())?;
        let database = handle.database()?;
        database
            .call(move |store| {
                store.set_thread_status(&record.id, record.status, record.updated_at)
            })
            .await?;
        handle.changed()
    }

    pub(super) async fn settle(handle: &WorkspaceHandle, id: &ThreadId) -> Result<()> {
        handle.update_thread(id, |thread| thread.busy = false)?;
        drop_questions(handle, id).await?;
        handle.changed()
    }

    async fn drop_questions(handle: &WorkspaceHandle, id: &ThreadId) -> Result<()> {
        handle.update(|workspace, _| take_thread_replies(workspace, id))?;
        clear_interactions(handle, id).await
    }

    pub(crate) async fn record_start_failure(
        handle: &WorkspaceHandle,
        id: &ThreadId,
        error: OpError,
    ) -> Result<()> {
        let kinds = vec![kg_domain::EventKind::Failed {
            error: Some(error.to_string()),
        }];
        handle.events(id.clone(), kinds).await?;
        status(handle, id, ThreadStatus::Error).await?;
        Err(error)
    }
}

mod run_state {
    use kg_domain::ThreadId;
    use kg_terminal::{Finished, Terminal, View};

    use crate::end::{End, Loss};
    use crate::runtime::RuntimeTask;

    #[derive(Default)]
    pub(crate) struct Run {
        pub(crate) shown: Option<Shown>,
        pub(crate) acp: Option<crate::thread::acp::Acp>,
        pub(crate) acp_task: Option<RuntimeTask<()>>,
        pub(crate) chunk_status: Option<std::sync::Arc<crate::thread::acp::ChunkStatus>>,
        pub(crate) extras: Extras,
        pub(crate) size: Option<(u16, u16)>,
        pub(crate) started_seq: Option<u64>,
        pub(crate) saved: bool,
        pub(crate) end: Option<End>,
        pub(crate) loss: Option<Loss>,
        pub(crate) stopping: Option<StopReason>,
        pub(crate) stops: u64,
        pub(crate) exiting: bool,
        pub(crate) held_until: Option<std::time::Instant>,
        pub(crate) notes: std::collections::BTreeMap<ThreadId, String>,
        pub(crate) queue: crate::thread::queue::Queue,
    }

    impl Run {
        pub(crate) fn begin(&mut self, seq: u64) {
            self.started_seq = Some(seq);
            self.saved = false;
            self.loss = None;
            self.end = None;
        }

        pub(crate) fn unsaved(&self) -> Option<u64> {
            if matches!(self.shown, Some(Shown::Ended(_))) && !self.saved {
                self.started_seq
            } else {
                None
            }
        }

        pub(crate) fn release(&mut self) -> bool {
            if matches!(self.shown, Some(Shown::Ended(_))) {
                self.shown = None;
                self.loss = None;
            }
            !std::mem::take(&mut self.extras.open).is_empty()
        }
    }

    pub(crate) enum Shown {
        Running(Box<Terminal>),
        Ended(Finished),
    }

    impl Shown {
        pub(crate) fn view(&self) -> &View {
            match self {
                Self::Running(terminal) => terminal.view(),
                Self::Ended(finished) => finished.view(),
            }
        }

        pub(super) fn running(&self) -> Option<&Terminal> {
            match self {
                Self::Running(terminal) => Some(terminal),
                Self::Ended(_) => None,
            }
        }
    }

    #[derive(Default)]
    pub(crate) struct Extras {
        pub(super) open: Vec<(u32, Terminal)>,
        pub(super) last: u32,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum StopReason {
        Stop,
        Quit,
    }

    pub(crate) struct Watch {
        pub(crate) tx: async_channel::Sender<()>,
        pub(crate) rx: async_channel::Receiver<()>,
        #[cfg(any(test, feature = "test"))]
        pub(crate) ticks: usize,
    }

    impl Watch {
        pub(crate) fn new() -> Self {
            let (tx, rx) = async_channel::bounded(1);
            Self {
                tx,
                rx,
                #[cfg(any(test, feature = "test"))]
                ticks: 0,
            }
        }

        pub(crate) fn wake(&self) {
            let _ = self.tx.try_send(());
        }
    }
}

mod history {
    use kg_domain::{Event, EventKind, Role};

    pub(crate) const FALLBACK_CONTINUE_SUFFIX: &str =
        " This is a fresh session; the earlier conversation is replayed from the transcript.";

    pub(crate) fn is_fallback_notice(text: &str) -> bool {
        text.ends_with(FALLBACK_CONTINUE_SUFFIX)
    }

    const HISTORY_MAX_MESSAGES: usize = 20;
    const HISTORY_MAX_CHARS: usize = 8000;

    pub(crate) fn bounded_history(events: Vec<Event>) -> String {
        let mut rows: Vec<(String, String)> = Vec::new();
        for event in events {
            if let EventKind::Message { role, text, .. } = event.kind {
                let who = match role {
                    Role::User => "You",
                    Role::Agent => "Agent",
                };
                let mut line = text.trim().to_owned();
                if line.len() > 1000 {
                    line.truncate(line.floor_char_boundary(1000));
                }
                if !line.is_empty() {
                    rows.push((who.to_owned(), line));
                }
            }
        }
        if rows.is_empty() {
            return String::new();
        }
        if rows.len() > HISTORY_MAX_MESSAGES {
            rows.drain(..rows.len() - HISTORY_MAX_MESSAGES);
        }
        let header = "Earlier conversation (most recent last):\n";
        let budget = HISTORY_MAX_CHARS.saturating_sub(header.len());
        let mut tail_first: Vec<&(String, String)> = Vec::new();
        let mut used = 0usize;
        for row in rows.iter().rev() {
            let entry_len = row.0.len() + 2 + row.1.len() + 1;
            if used + entry_len > budget {
                break;
            }
            used += entry_len;
            tail_first.push(row);
        }
        let mut out = String::from(header);
        for (who, line) in tail_first.iter().rev() {
            out.push_str(who);
            out.push_str(": ");
            out.push_str(line);
            out.push('\n');
        }
        out
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use kg_domain::{ThreadId, Timestamp};

        fn message(seq: u64, role: Role, text: &str) -> Event {
            Event {
                thread_id: ThreadId("thr_test".into()),
                seq,
                at: Timestamp(i64::try_from(seq).unwrap_or(i64::MAX)),
                kind: EventKind::Message {
                    role,
                    text: text.into(),
                    message_id: None,
                    origin: None,
                    attachments: Vec::new(),
                },
            }
        }

        #[test]
        fn a_long_line_cuts_on_a_char_boundary_and_empty_rows_seed_nothing() {
            let text = format!("{}é", "a".repeat(999));
            let out = bounded_history(vec![message(1, Role::User, &text)]);
            assert!(out.starts_with("Earlier conversation"), "{out:?}");
            assert!(
                out.contains(&format!("You: {}", "a".repeat(999))),
                "{out:?}"
            );
            assert!(
                !out.contains('é'),
                "the split character is dropped, not kept half: {out:?}"
            );
            assert!(bounded_history(Vec::new()).is_empty());
            assert!(
                bounded_history(vec![message(1, Role::User, "   ")]).is_empty(),
                "blank rows seed nothing"
            );
        }

        #[test]
        fn a_budget_overrun_keeps_the_newest_turns_in_order() {
            let mut events: Vec<Event> = (0..9)
                .map(|i| {
                    let role = if i % 2 == 0 { Role::User } else { Role::Agent };
                    message(i, role, &format!("m{i} {}", "o".repeat(994)))
                })
                .collect();
            events.push(message(9, Role::Agent, "recent reply"));
            let out = bounded_history(events);
            assert!(out.contains("Agent: recent reply"), "{out:?}");
            assert!(out.contains("m8 "), "the newest old turn stays: {out:?}");
            assert!(
                !out.contains("m0 "),
                "the oldest turn gives way to the newest: {out:?}"
            );
            assert!(
                !out.contains("m1 "),
                "the next oldest gives way too: {out:?}"
            );
            assert!(
                out.find("m8 ").unwrap() < out.find("recent reply").unwrap(),
                "the kept turns stay chronological: {out:?}"
            );
            assert!(out.len() <= HISTORY_MAX_CHARS);
        }
    }
}
