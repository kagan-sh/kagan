use kg_domain::{EnvironmentId, EnvironmentStatus, OpError, OpResult, ProjectId};

use crate::host::database::{Database, Result};
use crate::host::git::branch_list;
use crate::runtime::Runtime;
use crate::workspace::WorkspaceHandle;

pub(crate) async fn branches(
    database: &Database,
    runtime: &Runtime,
    id: ProjectId,
) -> Result<OpResult> {
    let project = database.project(&id).await?;
    let path = project.path;
    let list = runtime.spawn_blocking(move || branch_list(&path)).await?;
    Ok(OpResult::Branches(list))
}

pub(crate) async fn setup(
    database: &Database,
    runtime: &Runtime,
    id: ProjectId,
    rev: String,
) -> Result<OpResult> {
    let project = database.project(&id).await?;
    let path = project.path;
    let mut setup = runtime
        .spawn_blocking(move || super::pinned_setup(&path, &rev))
        .await;
    if let Some(setup) = &mut setup
        && let Some(hash) = setup.hash.clone()
    {
        let key = super::consent_key(&id);
        let stored = database.call(move |store| store.setting(&key)).await?;
        setup.consent = stored
            .and_then(|value| serde_json::from_value(value).ok())
            .filter(|consent: &kg_domain::SetupConsent| consent.hash == hash);
    }
    Ok(OpResult::Setup(setup))
}

pub(crate) async fn set_base(
    handle: &WorkspaceHandle,
    id: EnvironmentId,
    base: String,
) -> Result<OpResult> {
    if !kg_domain::valid_branch(&base) {
        return Err(OpError::Invalid(format!(
            "base branch {base} is not allowed"
        )));
    }
    let database = handle.database()?;
    let runtime = handle.runtime()?;
    let mut environment = database.environment(&id).await?;
    handle.refuse_removing_project(&environment.project_id)?;
    if environment.status != EnvironmentStatus::Destroyed && environment.path.exists() {
        let path = environment.path.clone();
        let known = runtime.spawn_blocking(move || branch_list(&path)).await?;
        if !known.names.iter().any(|branch| branch == &base) {
            return Err(OpError::Invalid(format!(
                "base branch {base} is not in this repository"
            )));
        }
    }
    environment.base_branch = Some(base);
    let environment = database.put_environment(environment).await?;
    Ok(OpResult::Environment(environment))
}
