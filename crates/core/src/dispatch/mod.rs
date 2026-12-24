mod diagnostics;
mod guide;
mod requests;
pub(crate) mod ui;

pub(crate) use requests::{contained, handle};

use std::path::PathBuf;

use kg_domain::{
    AutomationOp, EnvOp, EnvironmentOp, KeymapOp, MODE_CATEGORY, MessageOrigin, ModeRisk, NotifyOp,
    Op, OpResult, PluginOp, PluginPreviewOp, PreferenceOp, ProgramOp, ProjectOp, SavedPromptOp,
    SettingsOp, Sidebar, Slot, SlotChoice, TerminalOp, ThemeOp, ThreadOp, UpdateOp, UpdateTarget,
    order_sidebar_projects,
};

use crate::common::missing;
use crate::host::database::{Database, Result};
use crate::host::program::ProgramEnvironment;
use crate::project::section::section;
use crate::project::{add_project, remove as remove_project};
use crate::runtime::Runtime;
use crate::settings::{keymap, preference, theme};
use crate::thread::dispatch_thread;
use crate::workspace::WorkspaceHandle;
use crate::{PluginRequest, Requester};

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
    handle: &WorkspaceHandle,
    op: Op,
    requester: Option<Requester>,
    origin: Option<MessageOrigin>,
) -> Result<OpResult> {
    let database = handle.database()?;
    match op {
        Op::Guide { chapter } => Ok(crate::dispatch::guide::read(chapter)),
        Op::Skill(op) => crate::skill::run(handle, op).await,
        Op::Status {
            thread_id,
            project_id,
            environment_id,
        } => crate::dispatch::guide::status(handle, thread_id, project_id, environment_id).await,
        Op::Open => announce(handle, crate::WorkspaceEvent::Open),
        Op::Settings(SettingsOp::Open) => announce(handle, crate::WorkspaceEvent::Settings),
        Op::Notify(NotifyOp::Test) => announce(handle, crate::WorkspaceEvent::NotifyTest),
        Op::Settings(SettingsOp::Plugins) => {
            announce(handle, crate::WorkspaceEvent::SettingsPlugins)
        }
        Op::Settings(SettingsOp::Project { id }) => project_page(handle, &database, id).await,
        Op::Window(op) => announce(handle, crate::WorkspaceEvent::Window(op)),
        Op::Sidebar => database.call(read_sidebar).await,
        Op::Project(op) => project_op(handle, &database, op, requester).await,
        Op::Environment(EnvironmentOp::Get { id }) => {
            database.environment(&id).await.map(OpResult::Environment)
        }
        Op::Environment(EnvironmentOp::Restore { thread_id }) => {
            let result = crate::environment::restore(handle, thread_id).await?;
            handle.refresh().await?;
            Ok(OpResult::Environment(result))
        }
        Op::Environment(EnvironmentOp::Branches { project_id }) => {
            let runtime = handle.runtime()?;
            crate::environment::branches(&database, &runtime, project_id).await
        }
        Op::Environment(EnvironmentOp::Setup { project_id, rev }) => {
            let runtime = handle.runtime()?;
            crate::environment::setup(&database, &runtime, project_id, rev).await
        }
        Op::Program(op) => program_op(handle, &database, op, requester).await,
        Op::Env(op) => crate::host::variables::run(handle, op, requester).await,
        Op::Environment(EnvironmentOp::SetBase { id, base }) => {
            let runtime = handle.runtime()?;
            let result = crate::environment::set_base(&database, &runtime, id, base).await?;
            handle.refresh().await?;
            Ok(result)
        }
        Op::Environment(EnvironmentOp::Remove { id }) => {
            crate::environment::remove_again(handle, id).await
        }
        Op::Theme(op) => theme(handle, database, op).await,
        Op::Keymap(op) => keymap(handle, op).await,
        Op::Preference(op) => preference(handle, database, op).await,
        Op::Instructions(op) => crate::instructions::run(handle, op).await,
        Op::Ui(op) => crate::workspace::drive(handle, crate::UiJob::Op(op)).await,
        Op::Browser(op) => crate::workspace::drive(handle, crate::UiJob::Browser(op)).await,
        Op::Surface(op) => crate::workspace::drive(handle, crate::UiJob::Surface(op)).await,
        Op::Diff(
            op @ (kg_domain::DiffOp::Open { .. }
            | kg_domain::DiffOp::Annotate { .. }
            | kg_domain::DiffOp::Annotations { .. }
            | kg_domain::DiffOp::Clear { .. }),
        ) => crate::workspace::drive(handle, crate::UiJob::Diff(op)).await,
        Op::Diff(op) => {
            let (cache, runtime) = handle
                .update(|workspace, _| (workspace.diffs.clone(), workspace.runtime.clone()))?;
            crate::diff::run(database, cache, op, &runtime).await
        }
        Op::Preview(op) => {
            let runtime = handle.runtime()?;
            crate::preview::run(database, op, &runtime).await
        }
        Op::Diagnostics(op) => crate::dispatch::diagnostics::export(handle, op).await,
        Op::Update(op) => update_op(handle, op).await,
        Op::Usage(op) => crate::usage::run(handle, &database, op).await,
        Op::Thread(op) => dispatch_thread(handle, database, op, requester, origin).await,
        Op::Automation(op) => crate::automation::run(handle, database, op, requester).await,
        Op::Section(op) => section(handle, database, op).await,
        Op::SavedPrompt(op) => crate::saved_prompt::run(handle, database, op, requester).await,
        Op::Plugin(kg_domain::PluginOp::Start) => {
            announce(handle, crate::WorkspaceEvent::NewPlugin)
        }
        Op::Plugin(op) => handle.forward(PluginRequest::Plugin(op, requester)).await,
    }
}

async fn update_op(handle: &WorkspaceHandle, op: UpdateOp) -> Result<OpResult> {
    let database = handle.database()?;
    let updater = handle.read(|workspace, _| workspace.updater.clone())?;
    if op == UpdateOp::Check {
        updater.check().await?;
    }
    let automatic = crate::update::automatic_on(&database).await;
    Ok(OpResult::Update(updater.status(automatic)))
}

async fn program_op(
    handle: &WorkspaceHandle,
    database: &Database,
    op: ProgramOp,
    requester: Option<Requester>,
) -> Result<OpResult> {
    match op {
        ProgramOp::List { project_id } => {
            let setup = program_setup(handle)?;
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
            let setup = program_setup(handle)?;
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
            let setup = program_setup(handle)?;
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
            let runtime = handle.runtime()?;
            let result =
                crate::host::saved_program::save(database.clone(), name, line, acp, icon, &runtime)
                    .await;
            if result.is_ok() {
                handle.refresh().await?;
            }
            result
        }
        ProgramOp::Rename { name, to } => {
            let result = crate::host::saved_program::rename(database.clone(), name, to).await;
            if result.is_ok() {
                handle.refresh().await?;
            }
            result
        }
        ProgramOp::Remove { name } => {
            let result =
                crate::host::saved_program::remove(handle, database.clone(), requester, name).await;
            if result.is_ok() {
                handle.refresh().await?;
            }
            result
        }
        ProgramOp::Pin { name, pinned } => {
            let result = crate::host::saved_program::pin(database.clone(), name, pinned).await;
            if result.is_ok() {
                handle.refresh().await?;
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

fn program_setup(handle: &WorkspaceHandle) -> Result<ProgramSetup> {
    Ok(ProgramSetup {
        environment: handle.program_environment(),
        home: handle.program_home(),
        runtime: handle.runtime()?,
    })
}

async fn project_op(
    handle: &WorkspaceHandle,
    database: &Database,
    op: ProjectOp,
    requester: Option<Requester>,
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
            handle.refresh().await?;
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
            handle.refresh().await?;
            Ok(OpResult::Project(project))
        }
        ProjectOp::Reorder { id, before } => {
            let result = database
                .call(move |store| crate::project::reorder(store, &id, before.as_ref()))
                .await?;
            handle.refresh().await?;
            Ok(result)
        }
    }
}

// The page of a project that exists.
async fn project_page(
    handle: &WorkspaceHandle,
    database: &Database,
    id: kg_domain::ProjectId,
) -> Result<OpResult> {
    database.project(&id).await?;
    announce(handle, crate::WorkspaceEvent::ProjectSettings(id))
}

fn announce(handle: &WorkspaceHandle, event: crate::WorkspaceEvent) -> Result<OpResult> {
    handle.update(|_, cx| cx.emit(event))?;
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

/// Whether `op` asks the person, or is refused for a requester from outside the window.
/// Synthetic `kg ui` input is not the person and must refuse these before they run.
#[must_use]
pub fn asks_person(op: &Op) -> bool {
    match op {
        Op::Project(op) => match op {
            ProjectOp::Remove { .. } => true,
            ProjectOp::List
            | ProjectOp::Get { .. }
            | ProjectOp::Add { .. }
            | ProjectOp::SetProgram { .. }
            | ProjectOp::Reorder { .. } => false,
        },
        Op::Program(op) => match op {
            ProgramOp::Remove { .. } => true,
            ProgramOp::Discover { .. }
            | ProgramOp::AcpCatalog
            | ProgramOp::List { .. }
            | ProgramOp::Save { .. }
            | ProgramOp::Rename { .. }
            | ProgramOp::Pin { .. } => false,
        },
        Op::Env(op) => match op {
            EnvOp::Set { .. } | EnvOp::Remove { .. } => true,
            EnvOp::List { .. } => false,
        },
        Op::SavedPrompt(op) => match op {
            SavedPromptOp::Delete { .. } => true,
            SavedPromptOp::Add { .. }
            | SavedPromptOp::Edit { .. }
            | SavedPromptOp::Search { .. }
            | SavedPromptOp::Star { .. }
            | SavedPromptOp::Send { .. } => false,
        },
        Op::Thread(op) => thread_asks_person(op),
        Op::Automation(op) => automation_asks_person(op),
        Op::Preference(op) => match op {
            PreferenceOp::Set { key, .. } => Slot::ALL
                .iter()
                .any(|slot| slot.preference() == key.as_str()),
            PreferenceOp::Get { .. } => false,
        },
        Op::Plugin(op) => plugin_asks_person(op),
        Op::Status { .. }
        | Op::Guide { .. }
        | Op::Skill(_)
        | Op::Open
        | Op::Environment(_)
        | Op::Sidebar
        | Op::Section(_)
        | Op::Theme(_)
        | Op::Settings(_)
        | Op::Window(_)
        | Op::Surface(_)
        | Op::Keymap(_)
        | Op::Instructions(_)
        | Op::Ui(_)
        | Op::Notify(_)
        | Op::Browser(_)
        | Op::Diff(_)
        | Op::Preview(_)
        | Op::Diagnostics(_)
        | Op::Update(_)
        | Op::Usage(_) => false,
    }
}

fn thread_asks_person(op: &ThreadOp) -> bool {
    match op {
        ThreadOp::Delete { .. }
        | ThreadOp::DeleteArchived
        | ThreadOp::DeleteArchivedMany { .. }
        | ThreadOp::EditSent { .. } => true,
        ThreadOp::Option { option, value, .. } => {
            option == MODE_CATEGORY && ModeRisk::of(value, value)
        }
        ThreadOp::Run(run) => crate::automation::risky_choices(&run.options),
        ThreadOp::Get { .. }
        | ThreadOp::List { .. }
        | ThreadOp::Stop { .. }
        | ThreadOp::Cancel { .. }
        | ThreadOp::Input { .. }
        | ThreadOp::Resize { .. }
        | ThreadOp::Screen { .. }
        | ThreadOp::Scroll { .. }
        | ThreadOp::Select { .. }
        | ThreadOp::Copy { .. }
        | ThreadOp::Report { .. }
        | ThreadOp::Paste { .. }
        | ThreadOp::Send { .. }
        | ThreadOp::Queue { .. }
        | ThreadOp::Unqueue { .. }
        | ThreadOp::EditQueued { .. }
        | ThreadOp::Steer { .. }
        | ThreadOp::Continue { .. }
        | ThreadOp::Terminal(_)
        | ThreadOp::Turn(_)
        | ThreadOp::Details { .. }
        | ThreadOp::Links { .. }
        | ThreadOp::Archive { .. }
        | ThreadOp::Unarchive { .. }
        | ThreadOp::SetPinned { .. }
        | ThreadOp::Notify { .. }
        | ThreadOp::Rename { .. }
        | ThreadOp::Move { .. }
        | ThreadOp::SetParent { .. }
        | ThreadOp::MarkRead { .. }
        | ThreadOp::Metadata { .. }
        | ThreadOp::SetMetadata { .. }
        | ThreadOp::Events { .. }
        | ThreadOp::WaitEvent { .. }
        | ThreadOp::Wait { .. }
        | ThreadOp::Ask { .. }
        | ThreadOp::Search { .. }
        | ThreadOp::StartAgain { .. }
        | ThreadOp::Tools { .. }
        | ThreadOp::Files { .. }
        | ThreadOp::CallTool { .. }
        | ThreadOp::Interactions { .. } => false,
    }
}

fn automation_asks_person(op: &AutomationOp) -> bool {
    match op {
        AutomationOp::Delete { .. } => true,
        AutomationOp::Add { .. } | AutomationOp::Update { .. } => {
            crate::automation::risky_options(op)
        }
        AutomationOp::Run { .. }
        | AutomationOp::Pause { .. }
        | AutomationOp::Resume { .. }
        | AutomationOp::List { .. }
        | AutomationOp::Open { .. } => false,
    }
}

fn plugin_asks_person(op: &PluginOp) -> bool {
    match op {
        PluginOp::Install { .. }
        | PluginOp::Remove { .. }
        | PluginOp::Preview {
            op: PluginPreviewOp::Start { .. },
        }
        | PluginOp::Use {
            id: SlotChoice::Plugin(_),
            ..
        } => true,
        PluginOp::Reload { .. } | PluginOp::Dev { .. } => false,
        PluginOp::Update { target, .. } => match target {
            UpdateTarget::One(_) | UpdateTarget::All => false,
        },
        PluginOp::CancelInstall | PluginOp::Start => false,
        PluginOp::Cli { .. } | PluginOp::Command { .. } => false,
        PluginOp::New { .. } | PluginOp::Check { .. } | PluginOp::Share { .. } => false,
        PluginOp::Preview {
            op: PluginPreviewOp::Stop { .. } | PluginPreviewOp::List,
        } => false,
        PluginOp::Logs { .. } | PluginOp::Types { .. } | PluginOp::List => false,
        PluginOp::Outdated => false,
        PluginOp::Index { .. } | PluginOp::Search { .. } => false,
        PluginOp::Enable { .. } | PluginOp::Disable { .. } | PluginOp::Rail { .. } => false,
        PluginOp::Config { .. } => false,
        PluginOp::Use {
            id: SlotChoice::Kagan,
            ..
        } => false,
    }
}

pub(crate) fn inline(op: &Op, requester: Option<&Requester>) -> bool {
    match op {
        Op::Automation(automation @ (AutomationOp::Add { .. } | AutomationOp::Update { .. }))
            if requester.is_some()
                && (matches!(automation, AutomationOp::Update { .. })
                    || crate::automation::risky_options(automation)) =>
        {
            false
        }
        _ => serialized(op),
    }
}

/// Whether the ordered intake awaits the op before reading the next request. An op that asks a
/// person, waits on a page, or may run long runs detached and answers on its own oneshot.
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
