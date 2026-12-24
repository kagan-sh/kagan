use std::path::{Path, PathBuf};

use kg_domain::{OpError, OpResult, ProgramSource, ProjectId, ProviderCatalog};

use super::{ProgramEnvironment, discover, read_environment, versions};
use crate::host::database::{Database, Result};
use crate::runtime::Runtime;

/// The programs a new thread can run: the known agents, the shell, then the saved programs.
/// Only the known agents get a version, because only they are safe to run for one.
pub(crate) async fn list(
    database: &Database,
    runtime: &Runtime,
    environment: Option<ProgramEnvironment>,
    home: Option<PathBuf>,
    include_versions: bool,
    project_id: Option<ProjectId>,
) -> Result<OpResult> {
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
    database: &Database,
    runtime: &Runtime,
    environment: Option<ProgramEnvironment>,
    home: Option<PathBuf>,
) -> Result<OpResult> {
    let saved = database.call(|store| store.saved_programs()).await?;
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
