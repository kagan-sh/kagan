mod acp;
pub(crate) mod agent;
pub(crate) mod archive;
mod conversation;
mod details;
pub(crate) mod extra;
mod files;
pub(crate) mod finish;
mod fork;
mod gitdir;
mod halt;
mod history;
mod interaction;
pub(crate) mod notify;
mod options;
mod parent;
mod program;
pub(crate) mod queue;
mod read;
mod run;
mod run_state;
mod search;
mod send;
mod start;
mod status;
pub(crate) mod terminal;
pub(crate) mod turn_state;

pub(crate) use agent::note_with;
pub(crate) use archive::sweep_archived;

#[cfg(test)]
pub(crate) use acp::command::resolve_acp;
pub(crate) use gitdir::linked_git_common_dir;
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
use gpui::Context;
use kg_domain::{
    EnvironmentProvider, MessageOrigin, OpError, OpResult, PluginId, ProjectId, ProjectKind,
    Run as RunOp, ThreadId, ThreadOp,
};

use crate::Requester;
#[cfg(any(test, feature = "test"))]
use crate::Workspace;
use crate::common::missing;
use crate::host::database::{Database, Result};
use crate::runtime::RuntimeTask;
use crate::workspace::WorkspaceHandle;

use send::terminal_op;

use archive::{archive, delete, delete_archived, delete_archived_many, unarchive};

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
    match run::start(handle, *run) {
        Ok(started) => handle.spawn(move |handle| async move {
            let (thread, result) = started.await;
            let result = result?;
            if let Some(id) = &thread {
                if !options.is_empty() {
                    choose_options(&handle, id, &options, requester).await?;
                }
                if let Some(text) = &prompt {
                    acp::prompt(&handle, id, text, Vec::new(), origin).await?;
                }
            }
            Ok(result)
        }),
        Err(error) => RuntimeTask::ready(Err(error)),
    }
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
    handle.update(|workspace, cx| {
        if let Some(thread) = workspace.threads.get(&id) {
            thread.update(cx, |thread, cx| {
                thread.record.last_read_at = Some(at);
                thread.record.mark = kg_domain::ThreadMark::None;
                cx.notify();
            });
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
            let thread = handle.thread(&id)?;
            stop(handle, &thread).await?;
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
        ThreadOp::Steer {
            id,
            text,
            message,
            attachments,
        } => queue::steer(handle, &id, text, attachments, message).await,
        ThreadOp::Queue { id } => queue::list(handle, &id),
        ThreadOp::EditQueued { id, message, text } => queue::edit(handle, &id, message, text).await,
        ThreadOp::Unqueue { id, message } => queue::remove(handle, &id, message).await,
        ThreadOp::Cancel { id } => acp::cancel(handle, &id).await,
        ThreadOp::Option { id, option, value } => {
            acp::option(handle, &id, &option, &value, requester).await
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
        ThreadOp::StartAgain { id } => start_again(handle, id).await,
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
        ThreadOp::Tools { id } => {
            let entity = handle.thread(&id)?;
            handle
                .run(move |this, cx| async move {
                    let mut cx = cx;
                    crate::skill::tools(&this, &entity, &mut cx).await
                })
                .await
        }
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
    Ok(OpResult::Thread(
        handle.read_thread(&id, |thread| thread.record.clone())?,
    ))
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
        let moved = handle.thread(&id)?;
        if handle.read_entity(&moved, |thread, _| thread.running()) {
            stop(handle, &moved).await?;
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
        return Ok(OpResult::Thread(
            handle.read_thread(&id, |thread| thread.record.clone())?,
        ));
    }
    let (stored_id, stored_project) = (id.clone(), project_id);
    database
        .call(move |store| store.set_thread_project(&stored_id, &stored_project, at))
        .await?;
    handle.refresh().await?;
    Ok(OpResult::Thread(
        handle.read_thread(&id, |thread| thread.record.clone())?,
    ))
}

pub(crate) fn child_notice(title: &str, error: Option<&str>, before_turn: bool) -> String {
    let because = error.map_or_default(|error| format!(": {error}"));
    if before_turn {
        format!("Child thread \"{title}\" failed before its first turn{because}.")
    } else {
        format!("Child thread \"{title}\" failed{because}.")
    }
}

#[cfg(any(test, feature = "test"))]
impl Workspace {
    fn pretend_turn(&mut self, id: &ThreadId, signal: turn_state::Signal, cx: &mut Context<Self>) {
        if let Some(thread) = self.threads.get(id) {
            let now = self.runtime.now();
            thread.update(cx, |thread, cx| {
                thread.turn.apply(signal, now);
                thread.busy = thread.turn.open();
                cx.notify();
            });
        }
    }

    pub fn pretend_chat(&mut self, id: &ThreadId, cx: &mut Context<Self>) {
        self.run_mut(id).acp = Some(acp::fake::connect(&self.runtime));
        self.pretend_turn(id, turn_state::Signal::Prompt, cx);
        self.watch.wake();
    }

    pub fn pretend_idle_chat(&mut self, id: &ThreadId, cx: &mut Context<Self>) {
        self.run_mut(id).acp = Some(acp::fake::connect(&self.runtime));
        self.pretend_turn(id, turn_state::Signal::PromptDone, cx);
        let id = id.clone();
        cx.spawn(async move |this, cx| {
            let handle = crate::workspace::WorkspaceHandle::new(&this, cx);
            queue::drain(&handle, &id).await;
        })
        .detach();
        self.watch.wake();
    }
}
