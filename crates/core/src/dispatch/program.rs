use std::path::Path;

use gpui::{AsyncApp, WeakEntity};
use kg_domain::{OpError, OpResult, ProgramSource, ProjectId, ProviderCatalog};

use crate::host::database::{Database, Result};
use crate::host::program::{discover, read_environment, versions};
use crate::workspace::core::Workspace;
use crate::workspace::program::{program_environment_of, program_home_of};

/// The programs a new thread can run: the known agents, the shell, then the saved programs.
/// Only the known agents get a version, because only they are safe to run for one.
pub(crate) async fn list(
    this: &WeakEntity<Workspace>,
    database: &Database,
    include_versions: bool,
    project_id: Option<ProjectId>,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let environment = program_environment_of(this, cx);
    let home = program_home_of(this, cx);
    if let Some(environment) = &environment
        && !Path::new(&environment.shell).is_file()
    {
        return Err(OpError::Failed(format!(
            "the shell {} is missing",
            Path::new(&environment.shell).display()
        )));
    }
    let project_program = match project_id {
        Some(id) => database.project(&id).await?.program,
        None => None,
    };
    let saved = database.call(|store| store.saved_programs()).await?;
    let runtime = crate::workspace::clock::runtime(this, cx)?;
    let programs = runtime
        .spawn_blocking(move || {
            let (path, pathext, shell) = read_environment(environment);
            let mut list = discover(
                path.as_deref(),
                pathext.as_deref(),
                shell.as_deref(),
                home.as_deref(),
                &saved,
                project_program.as_deref(),
            );
            if include_versions {
                versions(&mut list);
            }
            list
        })
        .await;
    Ok(OpResult::Programs(programs))
}

pub(crate) async fn acp_catalog(
    this: &WeakEntity<Workspace>,
    database: &Database,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let environment = program_environment_of(this, cx);
    let home = program_home_of(this, cx);
    let saved = database.call(|store| store.saved_programs()).await?;
    let runtime = crate::workspace::clock::runtime(this, cx)?;
    let programs = runtime
        .spawn_blocking(move || {
            let (path, pathext, shell) = read_environment(environment);
            discover(
                path.as_deref(),
                pathext.as_deref(),
                shell.as_deref(),
                home.as_deref(),
                &saved,
                None,
            )
        })
        .await;
    let catalog: Vec<(String, String)> = programs
        .programs
        .iter()
        .filter(|program| {
            program.installed()
                && program.acp
                && (program.source == ProgramSource::Known
                    || program.source == ProgramSource::Saved)
        })
        .map(|program| (program.command.clone(), program.label.clone()))
        .collect();
    let catalog = database
        .call(move |store| {
            let mut out = Vec::with_capacity(catalog.len());
            for (command, label) in catalog {
                let models = store
                    .latest_options(&command)?
                    .and_then(|options| options.into_iter().find(|option| option.is("model")))
                    .map_or_default(|option| option.values);
                out.push(ProviderCatalog {
                    command,
                    label,
                    models,
                });
            }
            Ok(out)
        })
        .await?;
    Ok(OpResult::AcpCatalog(catalog))
}
