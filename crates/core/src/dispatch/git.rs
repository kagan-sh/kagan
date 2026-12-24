use gpui::{AsyncApp, WeakEntity};
use kg_domain::{Environment, EnvironmentId, EnvironmentStatus, OpError, OpResult, ProjectId};

use crate::host::database::{Database, Result};
use crate::host::git::branch_list;
use crate::workspace::clock::missing;
use crate::workspace::core::Workspace;

pub(crate) async fn branches(
    this: &WeakEntity<Workspace>,
    database: &Database,
    id: ProjectId,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let project = database.project(&id).await?;
    let path = project.path;
    let runtime = crate::workspace::clock::runtime(this, cx)?;
    let list = runtime.spawn_blocking(move || branch_list(&path)).await?;
    Ok(OpResult::Branches(list))
}

pub(crate) async fn setup(
    this: &WeakEntity<Workspace>,
    database: &Database,
    id: ProjectId,
    rev: String,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let project = database.project(&id).await?;
    let path = project.path;
    let runtime = crate::workspace::clock::runtime(this, cx)?;
    let mut setup = runtime
        .spawn_blocking(move || crate::environment::pinned_setup(&path, &rev))
        .await;
    if let Some(setup) = &mut setup
        && let Some(hash) = setup.hash.clone()
    {
        let key = crate::environment::consent_key(&id);
        let stored = database.call(move |store| store.setting(&key)).await?;
        setup.consent = stored
            .and_then(|value| serde_json::from_value(value).ok())
            .filter(|consent: &kg_domain::SetupConsent| consent.hash == hash);
    }
    Ok(OpResult::Setup(setup))
}

pub(crate) async fn set_base(
    this: &WeakEntity<Workspace>,
    database: &Database,
    id: EnvironmentId,
    base: String,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    if !kg_domain::valid_branch(&base) {
        return Err(OpError::Invalid(format!(
            "base branch {base} is not allowed"
        )));
    }
    let mut environment = load(database, &id).await?;
    if environment.status != EnvironmentStatus::Destroyed && environment.path.exists() {
        let path = environment.path.clone();
        let runtime = crate::workspace::clock::runtime(this, cx)?;
        let known = runtime.spawn_blocking(move || branch_list(&path)).await?;
        if !known.names.iter().any(|branch| branch == &base) {
            return Err(OpError::Invalid(format!(
                "base branch {base} is not in this repository"
            )));
        }
    }
    environment.base_branch = Some(base);
    let saved = environment.clone();
    database
        .call(move |store| store.put_environment(&saved))
        .await?;
    Workspace::refresh(this, cx).await?;
    Ok(OpResult::Environment(environment))
}

async fn load(database: &Database, id: &EnvironmentId) -> Result<Environment> {
    let lookup = id.clone();
    database
        .call(move |store| store.environment(&lookup))
        .await?
        .ok_or_else(|| missing("environment", id))
}
