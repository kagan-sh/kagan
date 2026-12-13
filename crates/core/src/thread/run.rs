use std::ffi::OsString;
use std::path::{Path, PathBuf};

use gpui_kit::{AsyncApp, WeakEntity};
use kg_domain::{
    EventKind, Link, MAX_THREAD_HIERARCHY_DEPTH, NoticeSeverity, OpError, OpResult, Run, ThreadId,
    ThreadStatus, program_label,
};
use kg_process::pathext;

use super::clean_title;
use crate::Workspace;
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

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct AcpForwardedOptions {
    pub(crate) permission_mode: Option<String>,
    pub(crate) isolation: Option<String>,
    pub(crate) add_dirs: Vec<String>,
}

impl AcpForwardedOptions {
    pub(crate) fn is_empty(&self) -> bool {
        self.permission_mode.is_none() && self.isolation.is_none() && self.add_dirs.is_empty()
    }
}

pub(crate) struct ResolvedProgram {
    pub(crate) path: PathBuf,
    pub(crate) args: Vec<OsString>,
    pub(crate) forwarded: AcpForwardedOptions,
    pub(crate) unmapped: Vec<String>,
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
        forwarded: AcpForwardedOptions::default(),
        unmapped: Vec::new(),
    })
}

pub(crate) fn resolve_acp(
    line: &str,
    direct_acp: bool,
    environment: Option<&crate::host::program::ProgramEnvironment>,
    home: Option<&Path>,
) -> std::result::Result<ResolvedProgram, ResolveError> {
    if direct_acp {
        return resolve_program(line, environment, home);
    }
    let (name, person_args) = kg_domain::split_program(line).map_err(ResolveError::Line)?;
    let (program, args) =
        kg_domain::acp_command(line).ok_or_else(|| ResolveError::NoCommand(name.clone()))?;
    let own = Path::new(&name).file_stem() == Path::new(program).file_stem();
    let found = resolve_program(if own { line } else { program }, environment, home)?;
    let mut args: Vec<OsString> = args.iter().map(OsString::from).collect();
    if own {
        args.extend(person_args.into_iter().map(OsString::from));
        return Ok(ResolvedProgram {
            path: found.path,
            args,
            forwarded: AcpForwardedOptions::default(),
            unmapped: Vec::new(),
        });
    }
    let stem = Path::new(&name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    let (forwarded, unmapped) = extract_acp_options(stem, &person_args, &mut args);
    Ok(ResolvedProgram {
        path: found.path,
        args,
        forwarded,
        unmapped,
    })
}

const ISOLATION_FLAG: &str = concat!("--sand", "box");
const CODEX_ISOLATION_KEY: &str = concat!("sand", "box_mode");
const CODEX_WRITABLE_ROOTS_KEY: &str = concat!("sand", "box_workspace_write.writable_roots");

fn extract_acp_options(
    stem: &str,
    person_args: &[String],
    adapter_args: &mut Vec<OsString>,
) -> (AcpForwardedOptions, Vec<String>) {
    let mut forwarded = AcpForwardedOptions::default();
    let mut unmapped = Vec::new();
    let mut i = 0;
    while i < person_args.len() {
        let arg = &person_args[i];
        if let Some((flag, val)) = split_flag_value(person_args, &mut i, "--permission-mode") {
            if stem == "claude" && !kg_domain::ModeRisk::of(&val, &val) {
                forwarded.permission_mode = Some(val);
            } else {
                unmapped.push(format!("{flag} {val}"));
            }
        } else if let Some((flag, val)) = split_flag_value(person_args, &mut i, ISOLATION_FLAG)
            .or_else(|| split_flag_value(person_args, &mut i, "-s"))
        {
            if matches!(stem, "claude" | "codex") && is_safe_isolation(&val) {
                forwarded.isolation = Some(val);
            } else {
                unmapped.push(format!("{flag} {val}"));
            }
        } else if let Some((flag, val)) = split_flag_value(person_args, &mut i, "--add-dir") {
            if matches!(stem, "claude" | "codex") {
                forwarded.add_dirs.push(val);
            } else {
                unmapped.push(format!("{flag} {val}"));
            }
        } else {
            unmapped.push(arg.clone());
        }
        i += 1;
    }
    if stem == "codex" {
        if let Some(mode) = &forwarded.isolation {
            adapter_args.push(OsString::from("-c"));
            adapter_args.push(OsString::from(format!("{CODEX_ISOLATION_KEY}=\"{mode}\"")));
        }
        if !forwarded.add_dirs.is_empty()
            && let Ok(roots) = serde_json::to_string(&forwarded.add_dirs)
        {
            adapter_args.push(OsString::from("-c"));
            adapter_args.push(OsString::from(format!(
                "{CODEX_WRITABLE_ROOTS_KEY}={roots}"
            )));
        }
    }
    (forwarded, unmapped)
}

fn split_flag_value(args: &[String], index: &mut usize, name: &str) -> Option<(String, String)> {
    let arg = args.get(*index)?;
    if arg == name {
        let val = args.get(*index + 1)?.clone();
        *index += 1;
        Some((arg.clone(), val))
    } else {
        arg.strip_prefix(&format!("{name}="))
            .map(|val| (name.to_owned(), val.to_owned()))
    }
}

fn is_safe_isolation(val: &str) -> bool {
    matches!(val, "workspace-write" | "read-only")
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
    pub(crate) environment: crate::environment::Prepared,
    title: String,
    pub(crate) title_locked: bool,
    program: String,
    link: kg_domain::Link,
    visibility: kg_domain::Visibility,
    parent_thread_id: Option<ThreadId>,
    quiet: bool,
    lifecycle_owner_thread_id: Option<ThreadId>,
    metadata: Option<kg_domain::Metadata>,
    pub(crate) seed: Option<kg_store::Seed>,
    pub(crate) seed_notice: Option<EventKind>,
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
    let database = crate::workspace::database(this, cx)?;
    resolve_program(&run.program, environment.as_ref(), home.as_deref())
        .map_err(|error| OpError::Invalid(error.to_string()))?;
    if run.link == Link::Acp {
        let line = run.program.trim().to_owned();
        let direct_acp = database
            .call(move |store| {
                Ok(store
                    .saved_programs()?
                    .into_iter()
                    .any(|saved| saved.acp && saved.line.trim() == line))
            })
            .await?;
        resolve_acp(
            &run.program,
            direct_acp,
            environment.as_ref(),
            home.as_deref(),
        )
        .map_err(|error| OpError::Invalid(error.to_string()))?;
    }
    let program = run.program.clone();
    let project_id = run.project_id.clone();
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
        seed: None,
        seed_notice: None,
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
        seed,
        seed_notice,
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
    if let Some(parent_id) = &parent_thread_id {
        this.update(cx, |workspace, cx| {
            check_thread_hierarchy(
                |id| {
                    workspace
                        .threads
                        .get(id)
                        .and_then(|thread| thread.read(cx).record.parent_thread_id.clone())
                },
                parent_id,
                &thread_id,
            )
        })
        .map_err(closed)??;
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
    .map_err(crate::workspace::closed)?;
    Workspace::refresh(this, cx).await?;
    let entity = super::thread(this, &record.id, cx)?;
    super::start_program(this, &entity, super::agent::Start::First, cx).await?;
    Ok(OpResult::Thread(
        entity.read_with(cx, |thread, _| thread.record.clone()),
    ))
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
    fn extracts_safe_acp_options_and_reports_unmapped_flags() {
        let mut adapter = Vec::new();
        let (forwarded, unmapped) = super::extract_acp_options(
            "claude",
            &[
                "--permission-mode".into(),
                "acceptEdits".into(),
                super::ISOLATION_FLAG.into(),
                "workspace-write".into(),
                "--add-dir".into(),
                "/tmp/extra".into(),
                "--verbose".into(),
                "--permission-mode".into(),
                "bypassPermissions".into(),
            ],
            &mut adapter,
        );
        assert_eq!(forwarded.permission_mode.as_deref(), Some("acceptEdits"));
        assert_eq!(forwarded.isolation.as_deref(), Some("workspace-write"));
        assert_eq!(forwarded.add_dirs, vec!["/tmp/extra"]);
        assert_eq!(
            unmapped,
            vec!["--verbose", "--permission-mode bypassPermissions"]
        );

        let mut codex_adapter = Vec::new();
        let (codex_fwd, codex_unmapped) = super::extract_acp_options(
            "codex",
            &[
                super::ISOLATION_FLAG.into(),
                "workspace-write".into(),
                "--add-dir".into(),
                "/tmp/extra".into(),
                "--unknown".into(),
            ],
            &mut codex_adapter,
        );
        assert_eq!(codex_fwd.isolation.as_deref(), Some("workspace-write"));
        assert_eq!(
            codex_adapter,
            vec![
                std::ffi::OsString::from("-c"),
                std::ffi::OsString::from(format!(
                    "{}=\"workspace-write\"",
                    super::CODEX_ISOLATION_KEY
                )),
                std::ffi::OsString::from("-c"),
                std::ffi::OsString::from(format!(
                    "{}=[\"/tmp/extra\"]",
                    super::CODEX_WRITABLE_ROOTS_KEY
                )),
            ]
        );
        assert_eq!(codex_unmapped, vec!["--unknown"]);

        let mut other_adapter = Vec::new();
        let (other_fwd, other_unmapped) = super::extract_acp_options(
            "gemini",
            &[
                super::ISOLATION_FLAG.into(),
                "workspace-write".into(),
                "-s".into(),
                "read-only".into(),
                "--add-dir".into(),
                "/tmp/extra".into(),
            ],
            &mut other_adapter,
        );
        assert!(other_fwd.is_empty());
        assert!(other_adapter.is_empty());
        assert_eq!(
            other_unmapped,
            vec![
                format!("{} workspace-write", super::ISOLATION_FLAG),
                "-s read-only".to_owned(),
                "--add-dir /tmp/extra".to_owned(),
            ]
        );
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
