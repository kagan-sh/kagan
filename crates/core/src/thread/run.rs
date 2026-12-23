use gpui::{AsyncApp, Context, Task, WeakEntity};
use kg_domain::{
    EventKind, Link, MAX_THREAD_HIERARCHY_DEPTH, NoticeSeverity, OpError, OpResult, ProjectId, Run,
    ThreadId, ThreadStatus, program_label,
};

use tokio::sync::oneshot;

mod prepared;

pub(crate) use prepared::PreparedRun;

use super::acp::command::{resolve_acp_in, saved_as_acp};
use super::resolve_program;
use crate::Workspace;
use crate::common::{closed, id};
use crate::host::database::{Database, Result};
use crate::workspace::{Request, time};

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

pub(crate) async fn prepare(
    this: &WeakEntity<Workspace>,
    run: Run,
    cx: &mut AsyncApp,
) -> Result<PreparedRun> {
    let environment = crate::workspace::program_environment_of(this, cx);
    let home = crate::workspace::program_home_of(this, cx);
    let data_dir = this
        .read_with(cx, |workspace, _| workspace.data_dir.clone())
        .map_err(closed)?;
    let database = crate::workspace::database(this, cx)?;
    resolve_program(&run.program, environment.as_ref(), home.as_deref())
        .map_err(|error| OpError::Invalid(error.to_string()))?;
    if run.link == Link::Acp {
        let direct_acp = saved_as_acp(&database, &run.program).await?;
        resolve_acp_in(
            &run.program,
            direct_acp,
            environment.as_ref(),
            home.as_deref(),
            Some(&data_dir),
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
        crate::environment::prepare(this, &project, run.environment, branch, &title, cx).await?;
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
        seed: None,
        seed_notice: None,
    })
}

/// A run's result, and the thread it made. The thread is known once the run has been prepared,
/// so a run that then fails still names the thread it left behind.
pub(crate) type RunOutcome = (Option<kg_domain::ThreadId>, Result<OpResult>);

impl Workspace {
    /// Starts a run in its project. It prepares until committed or failed, so removing the project
    /// waits for it. The run finishes even if the caller stops waiting.
    pub(crate) fn start_run(
        &mut self,
        run: Run,
        cx: &mut Context<Self>,
    ) -> Result<Task<RunOutcome>> {
        let project = run.project_id.clone();
        if self.removing_projects.contains(&project) {
            return Err(OpError::Invalid("this project is being removed".into()));
        }
        *self.preparing_projects.entry(project.clone()).or_default() += 1;
        let (reply, receive) = oneshot::channel();
        cx.spawn(async move |this, cx| {
            let outcome = start_run(&this, run, cx).await;
            let _ = this.update(cx, |workspace, _| workspace.finish_preparing(&project));
            let _ = reply.send(outcome);
        })
        .detach();
        Ok(cx.spawn(async move |_, _| {
            receive
                .await
                .unwrap_or((None, Err(closed("workspace closed"))))
        }))
    }

    fn finish_preparing(&mut self, project: &ProjectId) {
        let Some(count) = self.preparing_projects.get_mut(project) else {
            return;
        };
        *count = count.saturating_sub(1);
        if *count == 0 {
            self.preparing_projects.remove(project);
        }
    }
}

async fn start_run(this: &WeakEntity<Workspace>, run: Run, cx: &mut AsyncApp) -> RunOutcome {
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
        seed,
        seed_notice,
    } = prepared;
    let database = crate::workspace::database(this, cx)?;
    check_relatives(
        this,
        &project.id,
        &thread_id,
        parent_thread_id.as_ref(),
        lifecycle_owner_thread_id.as_ref(),
        cx,
    )?;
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
    let mut kinds = created_with(notices);
    if seed.is_some() {
        kinds.retain(|kind| !matches!(kind, EventKind::Created));
    }
    let kinds = kinds.into_iter().chain(seed_notice);
    let events = database
        .call(move |store| store.create_thread(&saved, metadata.as_ref(), kinds, seed.as_ref()))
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
    .map_err(crate::common::closed)?;
    Workspace::refresh(this, cx).await?;
    let entity = crate::workspace::thread(this, &record.id, cx)?;
    super::start::start_program(this, &entity, super::conversation::Start::First, cx).await?;
    Ok(OpResult::Thread(
        entity.read_with(cx, |thread, _| thread.record.clone()),
    ))
}

fn check_relatives(
    this: &WeakEntity<Workspace>,
    project_id: &ProjectId,
    new_id: &ThreadId,
    parent: Option<&ThreadId>,
    lifecycle_owner: Option<&ThreadId>,
    cx: &mut AsyncApp,
) -> Result<()> {
    for id in [parent, lifecycle_owner].into_iter().flatten() {
        let fits = crate::workspace::thread(this, id, cx)?.read_with(cx, |thread, _| {
            thread.record.project_id == *project_id && thread.record.archived_at.is_none()
        });
        if !fits {
            return Err(OpError::Invalid(
                "parent and lifecycle owner must be unarchived and in this project".into(),
            ));
        }
    }
    let Some(parent_id) = parent else {
        return Ok(());
    };
    this.update(cx, |workspace, cx| {
        check_thread_hierarchy(
            |id| {
                workspace
                    .threads
                    .get(id)
                    .and_then(|thread| thread.read(cx).record.parent_thread_id.clone())
            },
            parent_id,
            new_id,
        )
    })
    .map_err(closed)?
    .map(|_| ())
}

fn check_thread_hierarchy(
    parent_of: impl Fn(&ThreadId) -> Option<ThreadId>,
    parent_id: &ThreadId,
    new_id: &ThreadId,
) -> Result<usize> {
    let mut seen = std::collections::HashSet::new();
    seen.insert(new_id.clone());
    let mut depth = 1usize;
    let mut current = Some(parent_id.clone());
    while let Some(id) = current {
        if !seen.insert(id.clone()) {
            return Err(OpError::Invalid("thread hierarchy cycle detected".into()));
        }
        if depth > MAX_THREAD_HIERARCHY_DEPTH {
            return Err(OpError::Invalid(format!(
                "child thread depth exceeds the limit of {MAX_THREAD_HIERARCHY_DEPTH}"
            )));
        }
        current = parent_of(&id);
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
            super::check_thread_hierarchy(|id| parents.get(id).cloned(), &t4, &t5).unwrap(),
            4
        );
        parents.insert(t5.clone(), t4.clone());
        let t6 = ThreadId("thr_6".into());
        assert!(super::check_thread_hierarchy(|id| parents.get(id).cloned(), &t5, &t6).is_err());

        parents.insert(t1.clone(), t2.clone());
        assert!(super::check_thread_hierarchy(|id| parents.get(id).cloned(), &t2, &t6).is_err());
    }
}
