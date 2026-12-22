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
mod interaction;
pub(crate) mod notify;
mod options;
mod parent;
mod program;
pub(crate) mod queue;
mod read;
mod run;
mod search;
pub(crate) mod terminal;
pub(crate) mod turn_state;

pub(crate) use agent::note_with;
pub(crate) use archive::sweep_archived;

pub(crate) use extra::Extras;
pub(crate) use finish::StopReason;
pub(crate) use gitdir::linked_git_common_dir;
pub(crate) use halt::{retire, stop};
pub(crate) use interaction::Raised;
pub(crate) use interaction::{Ask, Question, answer, cancel, clear_pending, raise, withdraw};
pub(crate) use options::choose as choose_options;
pub(crate) use program::{AcpForwardedOptions, resolve_program};
#[cfg(test)]
pub(crate) use program::{ResolveError, resolve_acp};
pub(crate) use read::{wait, wait_event};
pub(crate) use run::{PreparedRun, commit as commit_run, start_run};
pub(crate) use search::search;
pub(crate) use terminal::exited;
#[cfg(test)]
pub(crate) use terminal::remember;
pub(crate) use terminal::start_again;
pub(crate) use terminal::{Run, Shown, Watch};

use gpui::{App, AsyncApp, Entity, Task, WeakEntity};
use kg_domain::{
    EnvironmentProvider, MessageOrigin, OpError, OpResult, PluginId, ProjectId, ProjectKind,
    Run as RunOp, ThreadId, ThreadOp,
};

use crate::common::{closed, missing};
use crate::host::database::{Database, Result};
use crate::workspace::{runtime, time};
use crate::{Requester, Thread, Workspace};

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
        } => queue::steer(this, &id, text, attachments, message, cx).await,
        ThreadOp::Queue { id } => queue::list(this, &id, cx),
        ThreadOp::EditQueued { id, message, text } => {
            queue::edit(this, &id, message, text, cx).await
        }
        ThreadOp::Unqueue { id, message } => queue::remove(this, &id, message, cx).await,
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
        ThreadOp::Archive { id } => archive(this, database, id, cx).await,
        ThreadOp::Unarchive { id } => unarchive(this, database, id, cx).await,
        ThreadOp::Delete {
            id,
            approval_thread_id,
        } => delete(this, database, id, approval_thread_id, requester, cx).await,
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
        ThreadOp::StartAgain { id } => terminal::start_again(this, id, cx).await,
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

pub(crate) fn clean_title(title: &str) -> Result<String> {
    let title: String = title
        .chars()
        .filter(|ch| !kg_domain::unsafe_char(*ch))
        .collect();
    let title = title.trim();
    if title.is_empty() {
        return Err(OpError::Invalid("a thread needs a title".into()));
    }
    if title.chars().count() > kg_domain::TITLE_MAX {
        return Err(OpError::Invalid(format!(
            "a thread title is longer than {} characters",
            kg_domain::TITLE_MAX
        )));
    }
    Ok(title.to_owned())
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

pub(crate) fn link(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    cx: &mut AsyncApp,
) -> Result<kg_domain::Link> {
    Ok(thread(this, id, cx)?.read_with(cx, |thread, _| thread.record.link))
}

pub(crate) async fn type_text(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    text: &str,
    origin: Option<MessageOrigin>,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    if text.is_empty() {
        return Err(OpError::Invalid("send needs text".into()));
    }
    if text.len() > kg_domain::TEXT_MAX {
        return Err(OpError::Invalid(format!(
            "send is {} bytes; the cap is {} MiB",
            text.len(),
            kg_domain::TEXT_MAX >> 20
        )));
    }
    if link(this, id, cx)? == kg_domain::Link::Acp {
        return acp::prompt(this, id, text, Vec::new(), origin, cx).await;
    }
    terminal::send(this, id.clone(), text, origin, cx).await
}

async fn terminal_op(
    this: &WeakEntity<Workspace>,
    op: ThreadOp,
    origin: Option<MessageOrigin>,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let (id, terminal) = match &op {
        ThreadOp::Input { id, terminal, .. }
        | ThreadOp::Resize { id, terminal, .. }
        | ThreadOp::Screen { id, terminal, .. }
        | ThreadOp::Scroll { id, terminal, .. }
        | ThreadOp::Select { id, terminal, .. }
        | ThreadOp::Copy { id, terminal }
        | ThreadOp::Paste { id, terminal, .. }
        | ThreadOp::Report { id, terminal, .. } => (id.clone(), *terminal),
        _ => return Err(OpError::Invalid("not a terminal operation".into())),
    };
    if terminal.is_none() && link(this, &id, cx)? == kg_domain::Link::Acp {
        return match &op {
            ThreadOp::Input {
                text, attachments, ..
            } => acp::prompt(this, &id, text, attachments.clone(), origin, cx).await,
            _ => Err(acp::not_a_terminal()),
        };
    }
    if let ThreadOp::Input { attachments, .. } = &op
        && !attachments.is_empty()
    {
        return Err(OpError::Invalid(
            "files ride an agent prompt; a terminal thread takes text only".into(),
        ));
    }
    terminal::run(this, &id, terminal, op, cx)
}

pub(crate) async fn start_program(
    this: &WeakEntity<Workspace>,
    thread: &Entity<Thread>,
    start: agent::Start,
    cx: &mut AsyncApp,
) -> Result<()> {
    let id = thread.read_with(cx, |thread, _| thread.record.id.clone());
    if link(this, &id, cx)? == kg_domain::Link::Acp {
        return acp::start(this, thread, start, acp::Open::Stored, cx).await;
    }
    terminal::start(this, thread, start, cx).await
}

pub(crate) fn thread(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    cx: &mut AsyncApp,
) -> Result<Entity<Thread>> {
    this.update(cx, |workspace, _| workspace.threads.get(id).cloned())
        .map_err(closed)?
        .ok_or_else(|| missing("thread", id))
}

pub(crate) async fn ready_environment(
    database: &Database,
    id: &ThreadId,
) -> Result<kg_domain::Environment> {
    let lookup = id.clone();
    let record = database
        .call(move |store| store.thread(&lookup))
        .await?
        .ok_or_else(|| missing("thread", id))?;
    let environment_id = record
        .environment_id
        .ok_or_else(|| OpError::Invalid("thread has no environment".into()))?;
    let lookup = environment_id.clone();
    let environment = database
        .call(move |store| store.environment(&lookup))
        .await?
        .ok_or_else(|| missing("environment", &environment_id))?;
    if environment.status != kg_domain::EnvironmentStatus::Ready {
        return Err(OpError::Failed("environment is not ready".into()));
    }
    Ok(environment)
}

pub(crate) fn child_notice(title: &str, error: Option<&str>, before_turn: bool) -> String {
    let because = error.map_or_default(|error| format!(": {error}"));
    if before_turn {
        format!("Child thread \"{title}\" failed before its first turn{because}.")
    } else {
        format!("Child thread \"{title}\" failed{because}.")
    }
}

pub(crate) fn thread_folder(
    this: &WeakEntity<Workspace>,
    thread: &Entity<Thread>,
    cx: &mut AsyncApp,
) -> Result<std::path::PathBuf> {
    let environment = thread.read_with(cx, |thread, _| thread.record.environment_id.clone());
    this.update(cx, |workspace, cx| {
        environment
            .as_ref()
            .and_then(|id| workspace.environments.get(id))
            .map(|environment| environment.read(cx).record.path.clone())
    })
    .map_err(closed)?
    .ok_or_else(|| OpError::Invalid("the thread has no folder".into()))
}

pub(crate) async fn record_start_failure(
    this: &WeakEntity<Workspace>,
    thread: &Entity<Thread>,
    error: OpError,
    cx: &mut AsyncApp,
) -> Result<()> {
    let id = thread.read_with(cx, |thread, _| thread.record.id.clone());
    let kinds = vec![kg_domain::EventKind::Failed {
        error: Some(error.to_string()),
    }];
    Workspace::events(this, id, kinds, cx).await?;
    halt::status(this, thread, kg_domain::ThreadStatus::Error, cx).await?;
    Err(error)
}
