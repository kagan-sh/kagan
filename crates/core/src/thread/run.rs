use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui_kit::{AsyncApp, WeakEntity};
use kg_domain::{
    EventKind, Link, NoticeSeverity, OpError, OpResult, OptionChoice, Run, ThreadId, ThreadOption,
    ThreadStatus, program_label,
};
use kg_process::pathext;

use super::clean_title;
use crate::Workspace;
use crate::WorkspaceEvent;
use crate::host::database::{Database, Result};
use crate::host::program::locate;
use crate::workspace::{Request, RunOutcome, closed, id, missing, time};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub(crate) enum ResolveError {
    #[error("{0}")]
    Line(kg_domain::SplitProgramError),
    #[error("{0} has no ACP command")]
    NoCommand(String),
    #[error("program {0} was not found")]
    NotFound(String),
}

pub(crate) struct ResolvedProgram {
    pub(crate) path: PathBuf,
    pub(crate) args: Vec<OsString>,
}

/// The program named by `line`: words split on spaces, where single or double quotes keep spaces
/// together. A backslash is an ordinary character, so Windows paths work unquoted.
///
/// # Errors
///
/// The line is empty, a quote is unfinished, or the program is not on the login `PATH`.
pub(crate) fn resolve_program(
    line: &str,
    environment: Option<&crate::host::program::ProgramEnvironment>,
    home: Option<&Path>,
) -> std::result::Result<ResolvedProgram, ResolveError> {
    let (name, args) = kg_domain::split_program(line).map_err(ResolveError::Line)?;
    let found = locate(
        Path::new(&name),
        crate::host::program::search_path(environment).as_deref(),
        pathext().as_deref(),
        home,
    )
    .ok_or(ResolveError::NotFound(name))?;
    Ok(ResolvedProgram {
        path: found,
        args: args.into_iter().map(OsString::from).collect(),
    })
}

pub(crate) fn resolve_acp(
    line: &str,
    environment: Option<&crate::host::program::ProgramEnvironment>,
    home: Option<&Path>,
) -> std::result::Result<ResolvedProgram, ResolveError> {
    let (name, person_args) = kg_domain::split_program(line).map_err(ResolveError::Line)?;
    let (program, args) =
        kg_domain::acp_command(line).ok_or_else(|| ResolveError::NoCommand(name.clone()))?;
    let own = Path::new(&name).file_stem() == Path::new(program).file_stem();
    let found = resolve_program(if own { line } else { program }, environment, home)?;
    let mut args: Vec<OsString> = args.iter().map(OsString::from).collect();
    if own {
        args.extend(person_args.into_iter().map(OsString::from));
    }
    Ok(ResolvedProgram {
        path: found.path,
        args,
    })
}

pub(crate) fn worktree_branch(
    environment: &kg_domain::EnvironmentSpec,
    title: &str,
    thread_id: &ThreadId,
    prefix: &str,
) -> Result<Option<String>> {
    let requested = match environment {
        kg_domain::EnvironmentSpec::Worktree { branch, .. } => branch.as_deref(),
        kg_domain::EnvironmentSpec::ProjectOn {
            branch: kg_domain::ProjectBranch::New { .. },
        } => None,
        _ => return Ok(None),
    };
    let name = if let Some(name) = requested {
        name.to_owned()
    } else {
        let slug = kg_domain::branch_slug(title);
        if slug.is_empty() {
            let suffix = thread_id.0.strip_prefix("thr_").unwrap_or(&thread_id.0);
            format!("{prefix}thread-{suffix}")
        } else {
            format!("{prefix}{slug}")
        }
    };
    if kg_domain::valid_branch(&name) {
        Ok(Some(name))
    } else {
        Err(OpError::Invalid(format!(
            "branch name {name} is not allowed"
        )))
    }
}

pub(crate) struct PreparedRun {
    thread_id: ThreadId,
    project: kg_domain::Project,
    environment: crate::environment::Prepared,
    title: String,
    title_locked: bool,
    program: String,
    link: kg_domain::Link,
    visibility: kg_domain::Visibility,
    parent_thread_id: Option<ThreadId>,
    quiet: bool,
    lifecycle_owner_thread_id: Option<ThreadId>,
    metadata: Option<kg_domain::Metadata>,
}

impl PreparedRun {
    pub(crate) fn thread_id(&self) -> &ThreadId {
        &self.thread_id
    }
}

// The name of the one saved program whose line is `line`. Two names can share a line, and then
// the line does not say which one was picked, so the program's own name is used instead.
async fn saved_name(database: &Database, line: &str) -> Result<Option<String>> {
    let line = line.trim().to_owned();
    let saved = database.call(|store| store.saved_programs()).await?;
    let mut names = saved
        .into_iter()
        .filter(|program| program.line.trim() == line)
        .map(|program| program.name);
    Ok(match (names.next(), names.next()) {
        (Some(name), None) => Some(name),
        _ => None,
    })
}

pub(crate) async fn prepare(
    this: &WeakEntity<Workspace>,
    run: Run,
    cx: &mut AsyncApp,
) -> Result<PreparedRun> {
    let environment = crate::host::program::program_environment_of(this, cx);
    let home = crate::host::program::program_home_of(this, cx);
    resolve_program(&run.program, environment.as_ref(), home.as_deref())
        .map_err(|error| OpError::Invalid(error.to_string()))?;
    if run.link == Link::Acp {
        resolve_acp(&run.program, environment.as_ref(), home.as_deref())
            .map_err(|error| OpError::Invalid(error.to_string()))?;
    }
    let program = run.program.clone();
    let project_id = run.project_id.clone();
    let database = crate::workspace::database(this, cx)?;
    let project = database
        .call(move |store| store.project(&project_id))
        .await?
        .ok_or_else(|| missing("project", &run.project_id))?;
    let thread_id = ThreadId(id("thr"));
    let title_locked = run.title.is_some();
    let title = if let Some(title) = run.title.as_deref() {
        clean_title(title)?
    } else if let Some(name) = saved_name(&database, &run.program).await? {
        clean_title(&name)?
    } else {
        clean_title(&program_label(&run.program)).unwrap_or_else(|_| "Thread".into())
    };
    let prefix = database
        .call(|store| store.setting(kg_domain::prefs::BRANCH_PREFIX))
        .await?;
    let prefix = prefix
        .as_ref()
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    let branch = worktree_branch(&run.environment, &title, &thread_id, prefix)?;
    let environment =
        crate::environment::prepare(this, &project, run.environment, branch, &title, cx).await?;
    Ok(PreparedRun {
        thread_id,
        project,
        environment,
        title,
        title_locked,
        program,
        link: run.link,
        visibility: run.visibility.unwrap_or_default(),
        parent_thread_id: run.parent_thread_id,
        quiet: run.quiet,
        lifecycle_owner_thread_id: run.lifecycle_owner_thread_id,
        metadata: run.metadata,
    })
}

pub(crate) async fn start_run(
    this: &WeakEntity<Workspace>,
    run: Run,
    cx: &mut AsyncApp,
) -> RunOutcome {
    let prepared = match prepare(this, run, cx).await {
        Ok(prepared) => prepared,
        Err(error) => return (None, Err(error)),
    };
    let thread_id = prepared.thread_id().clone();
    let submitted = this
        .update(cx, |workspace, _| {
            workspace.submit(Request::Run(Box::new(prepared)))
        })
        .map_err(closed);
    let result = match submitted {
        Ok(submitted) => submitted.await,
        Err(error) => Err(error),
    };
    (Some(thread_id), result)
}

pub(crate) async fn commit(
    this: &WeakEntity<Workspace>,
    prepared: PreparedRun,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let PreparedRun {
        thread_id,
        project,
        environment,
        title,
        title_locked,
        program,
        link,
        visibility,
        parent_thread_id,
        quiet,
        lifecycle_owner_thread_id,
        metadata,
    } = prepared;
    let database = crate::workspace::database(this, cx)?;
    for id in [&parent_thread_id, &lifecycle_owner_thread_id]
        .into_iter()
        .flatten()
    {
        let record = super::thread(this, id, cx)?.read_with(cx, |thread, _| thread.record.clone());
        if record.project_id != project.id || record.archived_at.is_some() {
            return Err(OpError::Invalid(
                "parent and lifecycle owner must be unarchived and in this project".into(),
            ));
        }
    }
    let (environment, notices) =
        crate::environment::commit(&database, &project, environment).await?;
    crate::workspace::hold(this, crate::workspace::Hold::Run, cx).await;
    let at = time(this, cx)?;
    let record = kg_domain::Thread {
        id: thread_id,
        project_id: project.id,
        environment_id: Some(environment.id),
        title,
        title_locked,
        provider: program,
        link,
        status: ThreadStatus::Starting,
        visibility,
        parent_thread_id,
        quiet,
        notify: kg_domain::ThreadNotify::Default,
        lifecycle_owner_thread_id,
        section_id: None,
        pinned: false,
        last_read_at: Some(at),
        latest_attention_at: at,
        mark: kg_domain::ThreadMark::None,
        archived_at: None,
        created_at: at,
        updated_at: at,
    };
    let saved = record.clone();
    let events = database
        .call(move |store| store.create_thread(&saved, metadata.as_ref(), created_with(notices)))
        .await?;
    this.update(cx, |_, cx| {
        for event in events {
            cx.emit(crate::WorkspaceEvent::Event {
                event: Box::new(event),
                project_id: record.project_id.clone(),
            });
        }
        cx.notify();
    })
    .map_err(crate::workspace::closed)?;
    Workspace::refresh(this, cx).await?;
    let entity = super::thread(this, &record.id, cx)?;
    super::start_program(this, &entity, super::agent::Start::First, cx).await?;
    Ok(OpResult::Thread(
        entity.read_with(cx, |thread, _| thread.record.clone()),
    ))
}

fn created_with(notices: Vec<String>) -> Vec<EventKind> {
    let mut kinds = vec![EventKind::Created];
    kinds.extend(notices.into_iter().map(|text| EventKind::Notice {
        severity: NoticeSeverity::Warning,
        text,
    }));
    kinds
}

// The agent names its session, and its options, before the first prompt. A start that never
// answers is already failed by its own 30 s deadline; this is the backstop for everything after it.
const OPTIONS_WAIT: Duration = Duration::from_secs(35);

// An agent may announce its own catalog first and the configured providers' one after it, as
// opencode does, so a value missing from the first list gets this long to arrive.
const OPTION_GRACE: Duration = Duration::from_secs(5);

// Sets the options a run asked for, once the agent has said which it offers, so the first prompt
// cannot race the choice. An option or value the agent does not offer ends the run here, with the
// agent's own list in the error.
pub(crate) async fn choose(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    wanted: &[OptionChoice],
    cx: &mut AsyncApp,
) -> Result<()> {
    let mut offered = match offered(this, id, cx).await {
        Ok(offered) => offered,
        Err(error) => return failed(this, id, error, cx).await,
    };
    if !every_wanted(&offered, wanted) {
        offered = match wait_for(
            this,
            id,
            cx,
            |options| every_wanted(options, wanted),
            OPTION_GRACE,
        )
        .await
        {
            Ok(Some(later)) => later,
            Ok(None) => super::acp::last_options(this, id, cx).await?,
            Err(error) => return failed(this, id, error, cx).await,
        };
    }
    for choice in wanted {
        let Some(option) = offered.iter().find(|option| option.id == choice.id) else {
            let ids = offered
                .iter()
                .map(|option| option.id.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            let error = OpError::Invalid(format!(
                "the agent offers no option {}; it offers {ids}",
                choice.id
            ));
            return failed(this, id, error, cx).await;
        };
        if !option.offers(&choice.value) {
            let values = option
                .values
                .iter()
                .map(|value| value.value.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            let error = OpError::Invalid(format!(
                "the agent offers no {} for {}; it offers {values}",
                choice.value, choice.id
            ));
            return failed(this, id, error, cx).await;
        }
    }
    let mut changed = Vec::new();
    for choice in wanted {
        let current = offered
            .iter()
            .any(|option| option.id == choice.id && option.value == choice.value);
        if current {
            continue;
        }
        if let Err(error) = super::acp::option(this, id, &choice.id, &choice.value, cx).await {
            return failed(this, id, error, cx).await;
        }
        changed.push(choice.clone());
    }
    if changed.is_empty() {
        return Ok(());
    }
    let settled = wait_for(
        this,
        id,
        cx,
        |options: &[ThreadOption]| all_set(options, &changed),
        OPTIONS_WAIT,
    )
    .await?;
    if settled.is_some() {
        return Ok(());
    }
    let choice = &changed[changed.len() - 1];
    let error = OpError::Failed(format!(
        "the agent did not change {} to {}",
        choice.id, choice.value
    ));
    failed(this, id, error, cx).await
}

// A choice is in force only when its own option has the value: two options can share a value, such
// as `default`, and another option's value must not settle the wait.
fn all_set(options: &[ThreadOption], changed: &[OptionChoice]) -> bool {
    changed.iter().all(|choice| {
        options
            .iter()
            .any(|option| option.id == choice.id && option.value == choice.value)
    })
}

fn every_wanted(options: &[ThreadOption], wanted: &[OptionChoice]) -> bool {
    wanted.iter().all(|choice| {
        options
            .iter()
            .any(|option| option.id == choice.id && option.offers(&choice.value))
    })
}

async fn offered(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    cx: &mut AsyncApp,
) -> Result<Vec<ThreadOption>> {
    wait_for(
        this,
        id,
        cx,
        |options: &[ThreadOption]| !options.is_empty(),
        OPTIONS_WAIT,
    )
    .await?
    .ok_or_else(|| OpError::Failed("the agent offered no options".into()))
}

async fn wait_for(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    cx: &mut AsyncApp,
    wanted: impl Fn(&[ThreadOption]) -> bool,
    within: Duration,
) -> Result<Option<Vec<ThreadOption>>> {
    enum Seen {
        Options(Vec<ThreadOption>),
        Ended(OpError),
    }
    let (sent, received) = async_channel::unbounded();
    let watched = id.clone();
    let _subscription = this
        .update(cx, |_, cx| {
            cx.subscribe_self(move |_, event, _| {
                let WorkspaceEvent::Event { event, .. } = event else {
                    return;
                };
                if event.thread_id != watched {
                    return;
                }
                let seen = match &event.kind {
                    EventKind::Options { options } => Seen::Options(options.clone()),
                    EventKind::Failed { error } => Seen::Ended(OpError::Failed(
                        error.clone().unwrap_or_else(|| "the agent failed".into()),
                    )),
                    EventKind::Exited { .. } => Seen::Ended(OpError::Failed(
                        "the agent ended before it offered its options".into(),
                    )),
                    _ => return,
                };
                let _ = sent.try_send(seen);
            })
        })
        .map_err(closed)?;
    // The event may have landed between the start and this subscription, so the log is read too.
    let logged = super::acp::last_options(this, id, cx).await?;
    if wanted(&logged) {
        return Ok(Some(logged));
    }
    let deadline = cx.background_executor().timer(within);
    futures::pin_mut!(deadline);
    loop {
        let next = received.recv();
        futures::pin_mut!(next);
        match futures::future::select(deadline.as_mut(), next).await {
            futures::future::Either::Left(_) | futures::future::Either::Right((Err(_), _)) => {
                return Ok(None);
            }
            futures::future::Either::Right((Ok(Seen::Options(options)), _)) => {
                if wanted(&options) {
                    return Ok(Some(options));
                }
            }
            futures::future::Either::Right((Ok(Seen::Ended(error)), _)) => return Err(error),
        }
    }
}

// Ends a run whose options were refused, the way a start that fails ends: the agent is gone and
// the thread is `failed` with the reason.
async fn failed(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    error: OpError,
    cx: &mut AsyncApp,
) -> Result<()> {
    let _ = this.update(cx, |workspace, _| {
        crate::thread::terminal::request_stop(workspace, id);
    });
    super::finish::ended(
        this,
        id.clone(),
        super::finish::End {
            turn: None,
            events: vec![EventKind::Failed {
                error: Some(error.to_string()),
            }],
            status: ThreadStatus::Error,
        },
        cx,
    )
    .await?;
    Err(error)
}

#[cfg(test)]
mod tests {
    use kg_domain::{EnvironmentSpec, OptionChoice, ProjectBranch, ThreadId, ThreadOption};

    use super::{all_set, worktree_branch};

    fn thread() -> ThreadId {
        ThreadId("thr_abc123".into())
    }

    fn option(id: &str, value: &str) -> ThreadOption {
        ThreadOption {
            id: id.into(),
            name: id.into(),
            category: None,
            description: None,
            value: value.into(),
            values: Vec::new(),
        }
    }

    fn choice(id: &str, value: &str) -> OptionChoice {
        OptionChoice {
            id: id.into(),
            value: value.into(),
        }
    }

    #[test]
    fn a_choice_settles_only_when_its_own_option_has_the_value() {
        let options = [option("model", "high"), option("effort", "default")];
        assert!(
            !all_set(&options, &[choice("model", "default")]),
            "another option's `default` is not the model's"
        );
        assert!(all_set(&options, &[choice("effort", "default")]));
    }

    #[test]
    fn kagan_named_branches_get_the_prefix() {
        let worktree = EnvironmentSpec::Worktree {
            base_branch: None,
            branch: None,
        };
        let new_on_project = EnvironmentSpec::ProjectOn {
            branch: ProjectBranch::New {
                base: "main".into(),
            },
        };
        for spec in [&worktree, &new_on_project] {
            let branch = worktree_branch(spec, "Fix login", &thread(), "feat/").unwrap();
            assert_eq!(branch.as_deref(), Some("feat/fix-login"));
        }
        let empty_title = worktree_branch(&worktree, "!!", &thread(), "feat/").unwrap();
        assert_eq!(empty_title.as_deref(), Some("feat/thread-abc123"));
    }

    #[test]
    fn a_typed_branch_is_used_as_typed() {
        let typed = EnvironmentSpec::Worktree {
            base_branch: None,
            branch: Some("feat/login".into()),
        };
        let branch = worktree_branch(&typed, "Fix login", &thread(), "feat/").unwrap();
        assert_eq!(branch.as_deref(), Some("feat/login"));
    }

    #[test]
    fn an_empty_prefix_keeps_the_old_name() {
        let worktree = EnvironmentSpec::Worktree {
            base_branch: None,
            branch: None,
        };
        let branch = worktree_branch(&worktree, "Fix login", &thread(), "").unwrap();
        assert_eq!(branch.as_deref(), Some("fix-login"));
    }
}
