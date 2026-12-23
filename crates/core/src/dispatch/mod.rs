mod diagnostics;
mod guide;
mod requests;
pub(crate) mod ui;

pub(crate) use requests::handle;

use std::path::PathBuf;

use gpui::{AsyncApp, WeakEntity};
use kg_domain::{
    AutomationOp, EnvironmentOp, KeymapOp, MessageOrigin, NotifyOp, Op, OpResult, PreferenceOp,
    ProgramOp, ProjectOp, SettingsOp, Sidebar, TerminalOp, ThemeOp, ThreadOp,
    order_sidebar_projects,
};

use crate::common::{closed, missing};
use crate::host::database::{Database, Result};
use crate::host::program::ProgramEnvironment;
use crate::project::section::section;
use crate::project::{add_project, remove as remove_project};
use crate::runtime::Runtime;
use crate::settings::{keymap, preference, theme};
use crate::thread::dispatch_thread;
use crate::workspace::{WorkspaceHandle, forward};
use crate::{PluginRequest, Requester, Workspace};

fn read_sidebar(store: &mut kg_store::Store) -> kg_store::Result<OpResult> {
    Ok(OpResult::Sidebar(Sidebar::new(
        store.projects()?,
        store.sections()?,
        store.all_threads()?,
    )))
}

#[expect(
    clippy::cognitive_complexity,
    reason = "one arm per Op variant; the router is a flat table"
)]
pub(crate) async fn execute(
    this: &WeakEntity<Workspace>,
    op: Op,
    requester: Option<Requester>,
    origin: Option<MessageOrigin>,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let database = crate::workspace::database(this, cx)?;
    let handle = WorkspaceHandle::new(this, cx);
    match op {
        Op::Guide { chapter } => Ok(crate::dispatch::guide::read(chapter)),
        Op::Skill(op) => crate::skill::run(this, op, cx).await,
        Op::Status {
            thread_id,
            project_id,
            environment_id,
        } => crate::dispatch::guide::status(this, thread_id, project_id, environment_id, cx).await,
        Op::Open => announce(this, crate::WorkspaceEvent::Open, cx),
        Op::Settings(SettingsOp::Open) => announce(this, crate::WorkspaceEvent::Settings, cx),
        Op::Notify(NotifyOp::Test) => announce(this, crate::WorkspaceEvent::NotifyTest, cx),
        Op::Settings(SettingsOp::Plugins) => {
            announce(this, crate::WorkspaceEvent::SettingsPlugins, cx)
        }
        Op::Settings(SettingsOp::Project { id }) => project_page(this, &database, id, cx).await,
        Op::Window(op) => announce(this, crate::WorkspaceEvent::Window(op), cx),
        Op::Sidebar => database.call(read_sidebar).await,
        Op::Project(op) => project_op(&handle, this, &database, op, requester, cx).await,
        Op::Environment(EnvironmentOp::Get { id }) => {
            database.environment(&id).await.map(OpResult::Environment)
        }
        Op::Environment(EnvironmentOp::Restore { thread_id }) => {
            let runtime = crate::workspace::runtime(this, cx)?;
            let removing = this
                .update(cx, |workspace, _| workspace.removing.clone())
                .map_err(closed)?;
            let result =
                crate::environment::restore(&database, &runtime, &removing, thread_id).await?;
            Workspace::refresh(this, cx).await?;
            Ok(OpResult::Environment(result))
        }
        Op::Environment(EnvironmentOp::Branches { project_id }) => {
            let runtime = crate::workspace::runtime(this, cx)?;
            crate::environment::branches(&database, &runtime, project_id).await
        }
        Op::Environment(EnvironmentOp::Setup { project_id, rev }) => {
            let runtime = crate::workspace::runtime(this, cx)?;
            crate::environment::setup(&database, &runtime, project_id, rev).await
        }
        Op::Program(op) => program_op(this, &database, op, requester, cx).await,
        Op::Env(op) => crate::host::variables::run(this, op, requester, cx).await,
        Op::Environment(EnvironmentOp::SetBase { id, base }) => {
            let runtime = crate::workspace::runtime(this, cx)?;
            let result = crate::environment::set_base(&database, &runtime, id, base).await?;
            Workspace::refresh(this, cx).await?;
            Ok(result)
        }
        Op::Environment(EnvironmentOp::Remove { id }) => {
            crate::environment::remove_again(this, id, cx).await
        }
        Op::Theme(op) => theme(this, database, op, cx).await,
        Op::Keymap(op) => keymap(this, op, cx).await,
        Op::Preference(op) => preference(this, database, op, cx).await,
        Op::Instructions(op) => crate::instructions::run(this, op, cx).await,
        Op::Ui(op) => crate::workspace::drive(this, crate::UiJob::Op(op), cx).await,
        Op::Browser(op) => crate::workspace::drive(this, crate::UiJob::Browser(op), cx).await,
        Op::Surface(op) => crate::workspace::drive(this, crate::UiJob::Surface(op), cx).await,
        Op::Diff(
            op @ (kg_domain::DiffOp::Open { .. }
            | kg_domain::DiffOp::Annotate { .. }
            | kg_domain::DiffOp::Annotations { .. }
            | kg_domain::DiffOp::Clear { .. }),
        ) => crate::workspace::drive(this, crate::UiJob::Diff(op), cx).await,
        Op::Diff(op) => {
            let (cache, runtime) = this
                .update(cx, |workspace, _| {
                    (workspace.diffs.clone(), workspace.runtime.clone())
                })
                .map_err(closed)?;
            crate::diff::run(database, cache, op, &runtime).await
        }
        Op::Preview(op) => {
            let runtime = crate::workspace::runtime(this, cx)?;
            crate::preview::run(database, op, &runtime).await
        }
        Op::Diagnostics(op) => crate::dispatch::diagnostics::export(this, op, cx).await,
        Op::Update(op) => crate::update::run(&handle, op).await,
        Op::Usage(op) => crate::usage::run(&handle, &database, op).await,
        Op::Thread(op) => dispatch_thread(this, database, op, requester, origin, cx).await,
        Op::Automation(op) => crate::automation::run(this, database, op, requester, cx).await,
        Op::Section(op) => section(this, database, op, cx).await,
        Op::SavedPrompt(op) => crate::saved_prompt::run(this, database, op, requester, cx).await,
        Op::Plugin(kg_domain::PluginOp::Start) => {
            announce(this, crate::WorkspaceEvent::NewPlugin, cx)
        }
        Op::Plugin(op) => forward(this, PluginRequest::Plugin(op, requester), cx).await,
    }
}

async fn program_op(
    this: &WeakEntity<Workspace>,
    database: &Database,
    op: ProgramOp,
    requester: Option<Requester>,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    match op {
        ProgramOp::List { project_id } => {
            let setup = program_setup(this, cx)?;
            crate::host::program::list(
                database,
                &setup.runtime,
                setup.environment,
                setup.home,
                true,
                project_id,
            )
            .await
        }
        ProgramOp::Discover { project_id } => {
            let setup = program_setup(this, cx)?;
            crate::host::program::list(
                database,
                &setup.runtime,
                setup.environment,
                setup.home,
                false,
                project_id,
            )
            .await
        }
        ProgramOp::AcpCatalog => {
            let setup = program_setup(this, cx)?;
            crate::host::program::acp_catalog(
                database,
                &setup.runtime,
                setup.environment,
                setup.home,
            )
            .await
        }
        ProgramOp::Save {
            name,
            line,
            acp,
            icon,
        } => {
            let runtime = crate::workspace::runtime(this, cx)?;
            let result =
                crate::host::saved_program::save(database.clone(), name, line, acp, icon, &runtime)
                    .await;
            if result.is_ok() {
                Workspace::refresh(this, cx).await?;
            }
            result
        }
        ProgramOp::Rename { name, to } => {
            let result = crate::host::saved_program::rename(database.clone(), name, to).await;
            if result.is_ok() {
                Workspace::refresh(this, cx).await?;
            }
            result
        }
        ProgramOp::Remove { name } => {
            let result =
                crate::host::saved_program::remove(database.clone(), requester, name, cx).await;
            if result.is_ok() {
                Workspace::refresh(this, cx).await?;
            }
            result
        }
        ProgramOp::Pin { name, pinned } => {
            let result = crate::host::saved_program::pin(database.clone(), name, pinned).await;
            if result.is_ok() {
                Workspace::refresh(this, cx).await?;
            }
            result
        }
    }
}

struct ProgramSetup {
    environment: Option<ProgramEnvironment>,
    home: Option<PathBuf>,
    runtime: Runtime,
}

fn program_setup(this: &WeakEntity<Workspace>, cx: &mut AsyncApp) -> Result<ProgramSetup> {
    Ok(ProgramSetup {
        environment: crate::workspace::program_environment_of(this, cx),
        home: crate::workspace::program_home_of(this, cx),
        runtime: crate::workspace::runtime(this, cx)?,
    })
}

async fn project_op(
    handle: &WorkspaceHandle,
    this: &WeakEntity<Workspace>,
    database: &Database,
    op: ProjectOp,
    requester: Option<Requester>,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    match op {
        ProjectOp::List => {
            database
                .call(|store| {
                    let mut projects = store.projects()?;
                    order_sidebar_projects(&mut projects);
                    Ok(OpResult::Projects(projects))
                })
                .await
        }
        ProjectOp::Get { id } => database.project(&id).await.map(OpResult::Project),
        ProjectOp::Add { path } => {
            let project = database
                .call(move |store| Ok(add_project(store, &path)))
                .await??;
            Workspace::refresh(this, cx).await?;
            Ok(OpResult::Project(project))
        }
        ProjectOp::Remove { id } => remove_project(handle, id, requester).await,
        ProjectOp::SetProgram { id, program } => {
            let lookup = id.clone();
            let project = database
                .call(move |store| {
                    store.set_project_program(&lookup, program.as_deref())?;
                    store.project(&lookup)
                })
                .await?
                .ok_or_else(|| missing("project", &id))?;
            Workspace::refresh(this, cx).await?;
            Ok(OpResult::Project(project))
        }
        ProjectOp::Reorder { id, before } => {
            let result = database
                .call(move |store| crate::project::reorder(store, &id, before.as_ref()))
                .await?;
            Workspace::refresh(this, cx).await?;
            Ok(result)
        }
    }
}

// The page of a project that exists.
async fn project_page(
    this: &WeakEntity<Workspace>,
    database: &Database,
    id: kg_domain::ProjectId,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    database.project(&id).await?;
    announce(this, crate::WorkspaceEvent::ProjectSettings(id), cx)
}

fn announce(
    this: &WeakEntity<Workspace>,
    event: crate::WorkspaceEvent,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    this.update(cx, |_, cx| cx.emit(event)).map_err(closed)?;
    Ok(OpResult::Done)
}

fn thread_serialized(op: &ThreadOp) -> bool {
    match op {
        ThreadOp::Stop { .. }
        | ThreadOp::Cancel { .. }
        | ThreadOp::Steer { .. }
        | ThreadOp::EditQueued { .. }
        | ThreadOp::Unqueue { .. }
        | ThreadOp::Archive { .. }
        | ThreadOp::Unarchive { .. }
        | ThreadOp::SetPinned { .. }
        | ThreadOp::Notify { .. }
        | ThreadOp::Rename { .. }
        | ThreadOp::Move { .. }
        | ThreadOp::SetParent { .. }
        | ThreadOp::MarkRead { .. }
        | ThreadOp::SetMetadata { .. }
        | ThreadOp::StartAgain { .. }
        | ThreadOp::Turn(_)
        | ThreadOp::Terminal(TerminalOp::New { .. } | TerminalOp::Close { .. }) => true,
        ThreadOp::Run(_)
        | ThreadOp::Input { .. }
        | ThreadOp::Resize { .. }
        | ThreadOp::Screen { .. }
        | ThreadOp::Scroll { .. }
        | ThreadOp::Select { .. }
        | ThreadOp::Copy { .. }
        | ThreadOp::Paste { .. }
        | ThreadOp::Send { .. }
        | ThreadOp::Queue { .. }
        | ThreadOp::EditSent { .. }
        | ThreadOp::Continue { .. }
        | ThreadOp::Report { .. }
        | ThreadOp::Option { .. }
        | ThreadOp::Delete { .. }
        | ThreadOp::DeleteArchived
        | ThreadOp::DeleteArchivedMany { .. }
        | ThreadOp::Get { .. }
        | ThreadOp::List { .. }
        | ThreadOp::Metadata { .. }
        | ThreadOp::Events { .. }
        | ThreadOp::Tools { .. }
        | ThreadOp::Files { .. }
        | ThreadOp::CallTool { .. }
        | ThreadOp::Interactions { .. }
        | ThreadOp::WaitEvent { .. }
        | ThreadOp::Wait { .. }
        | ThreadOp::Ask { .. }
        | ThreadOp::Search { .. }
        | ThreadOp::Terminal(TerminalOp::List { .. })
        | ThreadOp::Details { .. }
        | ThreadOp::Links { .. } => false,
    }
}

fn saved_program_change(op: &ProgramOp) -> bool {
    matches!(
        op,
        ProgramOp::Save { .. } | ProgramOp::Rename { .. } | ProgramOp::Pin { .. }
    )
}

/// `dispatch::handle` awaits it before the loop reads the next envelope. An op that asks
/// (`ProjectOp::Remove`, `ThreadOp::Delete`, `AutomationOp::Delete`, `ProgramOp::Remove`, `SavedPromptOp::Delete`, and the plugin ops that approve powers or a
/// removal) is detached, and a detached handler submits its request only after the person
/// answers. UI ops are detached so a pending page action does not hold a person's answer.
pub(crate) fn serialized(op: &Op) -> bool {
    match op {
        Op::Env(_)
        | Op::Status { .. }
        | Op::Guide { .. }
        | Op::Skill(_)
        | Op::Open
        | Op::Settings(_)
        | Op::Notify(_)
        | Op::Window(_)
        | Op::Sidebar
        | Op::Project(ProjectOp::List | ProjectOp::Get { .. } | ProjectOp::Remove { .. })
        | Op::Program(
            ProgramOp::List { .. } | ProgramOp::Discover { .. } | ProgramOp::AcpCatalog,
        )
        | Op::Environment(
            EnvironmentOp::Get { .. }
            | EnvironmentOp::Branches { .. }
            | EnvironmentOp::Setup { .. },
        )
        | Op::Theme(ThemeOp::Get | ThemeOp::New { .. } | ThemeOp::Folder)
        | Op::Keymap(KeymapOp::Get | KeymapOp::Check { .. } | KeymapOp::Export { path: None })
        | Op::Preference(PreferenceOp::Get { .. })
        | Op::Instructions(kg_domain::InstructionsOp::Get { .. })
        | Op::Plugin(_)
        | Op::Diff(_)
        | Op::Preview(_)
        | Op::Diagnostics(_)
        | Op::Browser(_)
        | Op::Ui(_)
        | Op::Update(_)
        | Op::Usage(_)
        | Op::SavedPrompt(
            kg_domain::SavedPromptOp::Search { .. }
            | kg_domain::SavedPromptOp::Send { .. }
            | kg_domain::SavedPromptOp::Delete { .. },
        ) => false,
        Op::Project(
            ProjectOp::Add { .. } | ProjectOp::Reorder { .. } | ProjectOp::SetProgram { .. },
        )
        | Op::Environment(
            EnvironmentOp::Restore { .. }
            | EnvironmentOp::SetBase { .. }
            | EnvironmentOp::Remove { .. },
        )
        | Op::Theme(ThemeOp::Set { .. })
        | Op::Keymap(
            KeymapOp::Set { .. }
            | KeymapOp::Remove { .. }
            | KeymapOp::Export { path: Some(_) }
            | KeymapOp::Import { .. }
            | KeymapOp::Reset { .. },
        )
        | Op::Preference(PreferenceOp::Set { .. })
        | Op::Instructions(
            kg_domain::InstructionsOp::Set { .. } | kg_domain::InstructionsOp::Clear { .. },
        )
        | Op::Section(_)
        | Op::SavedPrompt(
            kg_domain::SavedPromptOp::Add { .. }
            | kg_domain::SavedPromptOp::Edit { .. }
            | kg_domain::SavedPromptOp::Star { .. },
        ) => true,
        Op::Program(op) => saved_program_change(op),
        Op::Automation(op) => {
            !matches!(op, AutomationOp::List { .. } | AutomationOp::Delete { .. })
        }
        Op::Surface(op) => !matches!(op, kg_domain::SurfaceOp::List),
        Op::Thread(op) => thread_serialized(op),
    }
}
