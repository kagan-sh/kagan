use kg_domain::{
    EventKind, Link, MAX_THREAD_HIERARCHY_DEPTH, NoticeSeverity, OpError, OpResult, ProjectId, Run,
    ThreadId, ThreadStatus, program_label,
};

use tokio::sync::oneshot;

pub(crate) use prepared::PreparedRun;

use super::acp::command::{resolve_acp_in, saved_as_acp};
use super::resolve_program;
use crate::Workspace;
use crate::common::{closed, id};
use crate::host::database::{Database, Result};
use crate::runtime::RuntimeTask;
use crate::workspace::{Request, WorkspaceHandle};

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

pub(crate) async fn prepare(handle: &WorkspaceHandle, run: Run) -> Result<PreparedRun> {
    let environment = handle.program_environment();
    let home = handle.program_home();
    let database = handle.database()?;
    resolve_program(&run.program, environment.as_ref(), home.as_deref())
        .map_err(|error| OpError::Invalid(error.to_string()))?;
    if run.link == Link::Acp {
        let direct_acp = saved_as_acp(&database, &run.program).await?;
        resolve_acp_in(
            &run.program,
            direct_acp,
            environment.as_ref(),
            home.as_deref(),
        )
        .map_err(|error| OpError::Invalid(error.to_string()))?;
    }
    let project = database.project(&run.project_id).await?;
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
        crate::environment::prepare(handle, &project, run.environment, branch, &title).await?;
    let pinned = run.options.iter().map(|choice| choice.id.clone()).collect();
    Ok(PreparedRun {
        thread_id,
        project,
        environment,
        title,
        title_locked,
        program: run.program,
        link: run.link,
        visibility: run.visibility.unwrap_or_default(),
        parent_thread_id: run.parent_thread_id,
        quiet: run.quiet,
        lifecycle_owner_thread_id: run.lifecycle_owner_thread_id,
        metadata: run.metadata,
        pinned,
        seed: None,
        seed_notice: None,
    })
}

pub(crate) fn start(handle: &WorkspaceHandle, run: Run) -> RuntimeTask<RunOutcome> {
    let task_project = run.project_id.clone();
    let (reply, receive) = oneshot::channel();
    handle
        .spawn(move |handle| async move {
            let outcome = start_run(&handle, run).await;
            let _ = handle.update(|workspace, _| workspace.finish_preparing(&task_project));
            let _ = reply.send(outcome);
        })
        .detach();
    handle.spawn(move |_| async move {
        receive
            .await
            .unwrap_or((None, Err(closed("workspace closed"))))
    })
}

impl Workspace {
    pub(crate) fn reserve_preparing(&mut self, project: &ProjectId) -> Result<()> {
        if self.removing_projects.contains(project) {
            return Err(OpError::Invalid("this project is being removed".into()));
        }
        *self.preparing_projects.entry(project.clone()).or_default() += 1;
        Ok(())
    }

    pub(crate) fn finish_preparing(&mut self, project: &ProjectId) {
        let Some(count) = self.preparing_projects.get_mut(project) else {
            return;
        };
        *count = count.saturating_sub(1);
        if *count == 0 {
            self.preparing_projects.remove(project);
        }
    }
}

async fn start_run(handle: &WorkspaceHandle, run: Run) -> RunOutcome {
    let prepared = match prepare(handle, run).await {
        Ok(prepared) => prepared,
        Err(error) => return (None, Err(error)),
    };
    let thread_id = prepared.thread_id().clone();
    let submitted =
        handle.update(|workspace, _| workspace.submit(Request::Run(Box::new(prepared))));
    let result = match submitted {
        Ok(submitted) => submitted.await,
        Err(error) => Err(error),
    };
    (Some(thread_id), result)
}

/// A run's result, and the thread it made. The thread is known once the run has been prepared,
/// so a run that then fails still names the thread it left behind.
pub(crate) type RunOutcome = (Option<kg_domain::ThreadId>, Result<OpResult>);

pub(crate) async fn commit(handle: &WorkspaceHandle, prepared: PreparedRun) -> Result<OpResult> {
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
        pinned,
        seed,
        seed_notice,
    } = prepared;
    let database = handle.database()?;
    check_relatives(
        handle,
        &project.id,
        &thread_id,
        parent_thread_id.as_ref(),
        lifecycle_owner_thread_id.as_ref(),
    )?;
    let (environment, notices) =
        crate::environment::commit(&database, &project, environment).await?;
    handle.hold(crate::workspace::Hold::Run).await;
    let at = handle.time()?;
    let record = kg_domain::Thread {
        id: thread_id,
        project_id: project.id,
        environment_id: Some(environment.id.clone()),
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
    let mut kinds = created_with(notices);
    if seed.is_some() {
        kinds.retain(|kind| !matches!(kind, EventKind::Created));
    }
    let kinds = kinds.into_iter().chain(seed_notice);
    let (record, events) = database
        .call(move |store| {
            let events = store.create_thread(&record, metadata.as_ref(), kinds, seed.as_ref())?;
            Ok((record, events))
        })
        .await?;
    let thread_id = handle.update(move |workspace, cx| {
        let thread_id = record.id.clone();
        for event in events {
            cx.emit(crate::WorkspaceEvent::Event {
                event: Box::new(event),
                project_id: record.project_id.clone(),
            });
        }
        workspace.environments.insert(
            environment.id.clone(),
            crate::Environment {
                record: environment,
            },
        );
        workspace
            .threads
            .insert(record.id.clone(), crate::Thread::new(record));
        workspace.changed(cx);
        thread_id
    })?;
    let stops = super::halt::stops(handle, &thread_id)?;
    handle.refresh().await?;
    super::start::start_program(
        handle,
        &thread_id,
        super::conversation::Start::First,
        stops,
        pinned,
    )
    .await?;
    Ok(OpResult::Thread(
        handle.read_thread(&thread_id, |thread| thread.record.clone())?,
    ))
}

fn check_relatives(
    handle: &WorkspaceHandle,
    project_id: &ProjectId,
    new_id: &ThreadId,
    parent: Option<&ThreadId>,
    lifecycle_owner: Option<&ThreadId>,
) -> Result<()> {
    for id in [parent, lifecycle_owner].into_iter().flatten() {
        let fits = handle.read_thread(id, |thread| {
            thread.record.project_id == *project_id && thread.record.archived_at.is_none()
        })?;
        if !fits {
            return Err(OpError::Invalid(
                "parent and lifecycle owner must be unarchived and in this project".into(),
            ));
        }
    }
    let Some(parent_id) = parent else {
        return Ok(());
    };
    handle
        .update(|workspace, _| {
            check_thread_hierarchy(
                |id| {
                    workspace
                        .threads
                        .get(id)
                        .and_then(|thread| thread.record.parent_thread_id.as_ref())
                },
                parent_id,
                new_id,
            )
        })?
        .map(|_| ())
}

fn check_thread_hierarchy<'a>(
    parent_of: impl Fn(&ThreadId) -> Option<&'a ThreadId>,
    parent_id: &'a ThreadId,
    new_id: &'a ThreadId,
) -> Result<usize> {
    let mut seen = std::collections::HashSet::new();
    seen.insert(new_id);
    let mut depth = 1usize;
    let mut current = Some(parent_id);
    while let Some(id) = current {
        if !seen.insert(id) {
            return Err(OpError::Invalid("thread hierarchy cycle detected".into()));
        }
        if depth > MAX_THREAD_HIERARCHY_DEPTH {
            return Err(OpError::Invalid(format!(
                "child thread depth exceeds the limit of {MAX_THREAD_HIERARCHY_DEPTH}"
            )));
        }
        current = parent_of(id);
        if current.is_some() {
            depth += 1;
        }
    }
    Ok(depth)
}

fn created_with(notices: Vec<String>) -> Vec<EventKind> {
    let mut kinds = vec![EventKind::Created];
    kinds.extend(notices.into_iter().map(|text| EventKind::Notice {
        severity: NoticeSeverity::Warning,
        text,
    }));
    kinds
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

#[cfg(test)]
mod tests {
    use kg_domain::{EnvironmentSpec, ProjectBranch, ThreadId};

    use super::worktree_branch;

    fn thread() -> ThreadId {
        ThreadId("thr_abc123".into())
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

    #[test]
    fn thread_hierarchy_enforces_depth_and_cycle_caps() {
        use std::collections::HashMap;
        let mut parents = HashMap::new();
        let t1 = ThreadId("thr_1".into());
        let t2 = ThreadId("thr_2".into());
        let t3 = ThreadId("thr_3".into());
        let t4 = ThreadId("thr_4".into());
        let t5 = ThreadId("thr_5".into());
        parents.insert(t2.clone(), t1.clone());
        parents.insert(t3.clone(), t2.clone());
        parents.insert(t4.clone(), t3.clone());
        assert_eq!(
            super::check_thread_hierarchy(|id| parents.get(id), &t4, &t5).unwrap(),
            4
        );
        parents.insert(t5.clone(), t4.clone());
        let t6 = ThreadId("thr_6".into());
        assert!(super::check_thread_hierarchy(|id| parents.get(id), &t5, &t6).is_err());

        parents.insert(t1.clone(), t2.clone());
        assert!(super::check_thread_hierarchy(|id| parents.get(id), &t2, &t6).is_err());
    }
}

mod prepared {
    use kg_domain::{EventKind, ThreadId};

    pub(crate) struct PreparedRun {
        pub(super) thread_id: ThreadId,
        pub(super) project: kg_domain::Project,
        pub(crate) environment: crate::environment::Prepared,
        pub(super) title: String,
        pub(crate) title_locked: bool,
        pub(super) program: String,
        pub(super) link: kg_domain::Link,
        pub(super) visibility: kg_domain::Visibility,
        pub(super) parent_thread_id: Option<ThreadId>,
        pub(super) quiet: bool,
        pub(super) lifecycle_owner_thread_id: Option<ThreadId>,
        pub(super) metadata: Option<kg_domain::Metadata>,
        pub(super) pinned: Vec<String>,
        pub(crate) seed: Option<kg_store::Seed>,
        pub(crate) seed_notice: Option<EventKind>,
    }

    impl PreparedRun {
        pub(crate) fn thread_id(&self) -> &ThreadId {
            &self.thread_id
        }
    }
}
