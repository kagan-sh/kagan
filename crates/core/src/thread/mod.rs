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
use gpui::{App, AsyncApp, Entity, Task, WeakEntity};
use kg_domain::{
    EnvironmentProvider, MessageOrigin, OpError, OpResult, PluginId, ProjectId, ProjectKind,
    Run as RunOp, ThreadId, ThreadOp,
};

use crate::common::{closed, missing};
use crate::host::database::{Database, Result};
use crate::workspace::{runtime, thread, time};
use crate::{Requester, Workspace};

use send::terminal_op;

use archive::{archive, delete, delete_archived, delete_archived_many, unarchive};

// The thread reads that wait for something to happen: an event, a turn's end, an edit, or a continue.
pub(crate) fn blocking(
    workspace: &Entity<Workspace>,
    op: ThreadOp,
    requester: Option<Requester>,
    cx: &mut App,
) -> Task<Result<OpResult>> {
    match op {
        ThreadOp::WaitEvent {
            id,
            kind,
            after_seq,
            timeout_ms,
        } => wait_event(workspace, id, &kind, after_seq, timeout_ms, cx),
        ThreadOp::Wait { id, timeout_ms } => wait(workspace, id, timeout_ms, cx),
        ThreadOp::EditSent { id, seq, text } => {
            let this = workspace.downgrade();
            cx.spawn(async move |cx| fork::edit_sent(&this, id, seq, text, requester, cx).await)
        }
        ThreadOp::Continue { id, after, title } => {
            let this = workspace.downgrade();
            cx.spawn(async move |cx| fork::continue_in_new(&this, id, after, title, cx).await)
        }
        _ => Task::ready(Err(OpError::Invalid("this operation does not wait".into()))),
    }
}

// Sets the agent options and sends the first prompt before returning, so neither can race.
pub(crate) fn run_with_options(
    workspace: &Entity<Workspace>,
    run: Box<RunOp>,
    requester: Option<Requester>,
    origin: Option<MessageOrigin>,
    cx: &mut App,
) -> Task<Result<OpResult>> {
    let options = run.options.clone();
    let prompt = run.prompt.clone();
    match workspace.update(cx, |workspace, cx| workspace.start_run(*run, cx)) {
        Ok(started) => {
            let this = workspace.downgrade();
            cx.spawn(async move |cx| {
                let (thread, result) = started.await;
                let result = result?;
                if let Some(id) = &thread {
                    if !options.is_empty() {
                        choose_options(&this, id, &options, requester, cx).await?;
                    }
                    if let Some(text) = &prompt {
                        acp::prompt(&this, id, text, Vec::new(), origin, cx).await?;
                    }
                }
                Ok(result)
            })
        }
        Err(error) => Task::ready(Err(error)),
    }
}

async fn set_notify(
    this: &WeakEntity<Workspace>,
    database: Database,
    id: ThreadId,
    level: kg_domain::ThreadNotify,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    database
        .call(move |store| store.set_notify(&id, level))
        .await?;
    Workspace::refresh(this, cx).await?;
    Ok(OpResult::Done)
}

async fn set_pinned(
    this: &WeakEntity<Workspace>,
    database: Database,
    id: ThreadId,
    pinned: bool,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    database
        .call(move |store| store.set_pinned(&id, pinned))
        .await?;
    Workspace::refresh(this, cx).await?;
    Ok(OpResult::Done)
}

async fn mark_read(
    this: &WeakEntity<Workspace>,
    database: Database,
    id: ThreadId,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let at = time(this, cx)?;
    let lookup = id.clone();
    database
        .call(move |store| store.mark_read(&lookup, at))
        .await?;
    crate::workspace::hold(this, crate::workspace::Hold::Read, cx).await;
    this.update(cx, |workspace, cx| {
        if let Some(thread) = workspace.threads.get(&id) {
            thread.update(cx, |thread, cx| {
                thread.record.last_read_at = Some(at);
                thread.record.mark = kg_domain::ThreadMark::None;
                cx.notify();
            });
        }
        workspace.touch();
    })
    .map_err(closed)?;
    crate::workspace::changed(this, cx)?;
    Ok(OpResult::Done)
}

async fn set_metadata(
    this: &WeakEntity<Workspace>,
    database: Database,
    id: ThreadId,
    plugin_id: PluginId,
    value: serde_json::Value,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    thread(this, &id, cx)?;
    database
        .call(move |store| store.set_thread_metadata(&id, &plugin_id, &value))
        .await?;
    crate::workspace::changed(this, cx)?;
    Ok(OpResult::Done)
}

#[expect(
    clippy::cognitive_complexity,
    clippy::too_many_lines,
    reason = "one arm per ThreadOp variant; the router is a flat table"
)]
pub(crate) async fn dispatch_thread(
    this: &WeakEntity<Workspace>,
    database: Database,
    op: ThreadOp,
    requester: Option<Requester>,
    origin: Option<MessageOrigin>,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let handle = crate::workspace::WorkspaceHandle::new(this, cx);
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
            let thread = thread(this, &id, cx)?;
            stop(this, &thread, cx).await?;
            Ok(OpResult::Done)
        }
        op @ (ThreadOp::Input { .. }
        | ThreadOp::Resize { .. }
        | ThreadOp::Screen { .. }
        | ThreadOp::Scroll { .. }
        | ThreadOp::Select { .. }
        | ThreadOp::Copy { .. }
        | ThreadOp::Paste { .. }
        | ThreadOp::Report { .. }) => terminal_op(this, op, origin, cx).await,
        ThreadOp::Send { id, text, file } => {
            if file.is_some() {
                return Err(OpError::Invalid("send the text, not a path".into()));
            }
            let Some(text) = text else {
                return Err(OpError::Invalid("pass the text or --file".into()));
            };
            type_text(this, &id, &text, origin, cx).await
        }
        ThreadOp::Steer {
            id,
            text,
            message,
            attachments,
        } => queue::steer(&handle, &id, text, attachments, message).await,
        ThreadOp::Queue { id } => queue::list(&handle, &id),
        ThreadOp::EditQueued { id, message, text } => {
            queue::edit(&handle, &id, message, text).await
        }
        ThreadOp::Unqueue { id, message } => queue::remove(&handle, &id, message).await,
        ThreadOp::Cancel { id } => acp::cancel(this, &id, cx).await,
        ThreadOp::Option { id, option, value } => {
            acp::option(this, &id, &option, &value, requester, cx).await
        }
        ThreadOp::Turn(op) => terminal::turn_hook(this, op, cx).await,
        ThreadOp::Terminal(op) => extra::run(this, op, cx).await,
        ThreadOp::Details { id } => {
            let (cache, runtime) = this
                .update(cx, |w, _| (w.diffs.clone(), w.runtime.clone()))
                .map_err(closed)?;
            details::read(database, cache, id, &runtime).await
        }
        ThreadOp::Links { id } => extra::links(this, id, cx).await,
        ThreadOp::Archive { id } => archive(&handle, database, id).await,
        ThreadOp::Unarchive { id } => unarchive(&handle, database, id).await,
        ThreadOp::Delete {
            id,
            approval_thread_id,
        } => delete(&handle, database, id, approval_thread_id, requester).await,
        ThreadOp::DeleteArchived => delete_archived(this, database, requester, cx).await,
        ThreadOp::DeleteArchivedMany { ids } => {
            delete_archived_many(this, database, ids, requester, cx).await
        }
        ThreadOp::Notify { id, level } => set_notify(this, database, id, level, cx).await,
        ThreadOp::SetPinned { id, pinned } => set_pinned(this, database, id, pinned, cx).await,
        ThreadOp::Rename { id, title } => rename(this, database, id, title, true, cx).await,
        ThreadOp::Move { id, project_id } => move_thread(this, database, id, project_id, cx).await,
        ThreadOp::SetParent {
            id,
            parent_thread_id,
        } => parent::set_parent(this, database, id, parent_thread_id, cx).await,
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
            interaction::ask(this, ask, requester, cx).await
        }
        ThreadOp::MarkRead { id } => mark_read(this, database, id, cx).await,
        ThreadOp::SetMetadata {
            id,
            plugin_id,
            value,
        } => set_metadata(this, database, id, plugin_id, value, cx).await,
        ThreadOp::StartAgain { id } => start_again(this, id, cx).await,
        ThreadOp::Get { id } => read::get(this, &id, cx),
        ThreadOp::List {
            project_id,
            archived,
            limit,
            before,
        } => read::list(database, project_id, archived, limit, before).await,
        ThreadOp::Metadata { id, plugin_id } => {
            read::metadata(this, database, id, plugin_id, cx).await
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
            read::events(this, database, id, log, cx).await
        }
        ThreadOp::Tools { id } => {
            let entity = thread(this, &id, cx)?;
            crate::skill::tools(this, &entity, cx).await
        }
        ThreadOp::Files { id } => files::files(database, id, &runtime(this, cx)?).await,
        ThreadOp::CallTool { id, name, input } => read::call_tool(this, id, name, input, cx).await,
        ThreadOp::Interactions { id } => read::interactions(this, database, id, cx).await,
    }
}

pub(crate) async fn rename_once(
    this: &WeakEntity<Workspace>,
    id: ThreadId,
    title: String,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let database = crate::workspace::database(this, cx)?;
    rename(this, database, id, title, false, cx).await
}

async fn rename(
    this: &WeakEntity<Workspace>,
    database: Database,
    id: ThreadId,
    title: String,
    force: bool,
    cx: &mut AsyncApp,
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
    Workspace::refresh(this, cx).await?;
    Ok(OpResult::Thread(
        thread(this, &id, cx)?.read_with(cx, |thread, _| thread.record.clone()),
    ))
}

async fn move_thread(
    this: &WeakEntity<Workspace>,
    database: Database,
    id: ThreadId,
    project_id: ProjectId,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let at = time(this, cx)?;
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
            !runtime(this, cx)?
                .spawn_blocking(move || crate::host::git::is_repository(&path))
                .await
        }
        Some(folder)
            if target.kind == ProjectKind::Standard
                && folder.provider == EnvironmentProvider::Project =>
        {
            let paths = [folder.path.clone(), target.path.clone()];
            runtime(this, cx)?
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
        let path = runtime(this, cx)?
            .spawn_blocking(move || dunce::canonicalize(path))
            .await?;
        let moved = thread(this, &id, cx)?;
        if moved.read_with(cx, |thread, _| thread.running()) {
            stop(this, &moved, cx).await?;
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
        Workspace::refresh(this, cx).await?;
        return Ok(OpResult::Thread(
            thread(this, &id, cx)?.read_with(cx, |thread, _| thread.record.clone()),
        ));
    }
    let (stored_id, stored_project) = (id.clone(), project_id);
    database
        .call(move |store| store.set_thread_project(&stored_id, &stored_project, at))
        .await?;
    Workspace::refresh(this, cx).await?;
    Ok(OpResult::Thread(
        thread(this, &id, cx)?.read_with(cx, |thread, _| thread.record.clone()),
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
