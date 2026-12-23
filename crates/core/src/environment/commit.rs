use kg_domain::{
    Environment, EnvironmentId, EnvironmentProvider as Provider, EnvironmentStatus, OpError,
    Project,
};

use super::prepared::Prepared;
use crate::common::id;
use crate::host::database::{Database, Result};

pub(crate) async fn commit(
    database: &Database,
    project: &Project,
    prepared: Prepared,
) -> Result<(Environment, Vec<String>)> {
    match prepared {
        Prepared::Reuse(id) => {
            let environment = database.environment(&id).await?;
            if environment.project_id != project.id
                || environment.status != EnvironmentStatus::Ready
            {
                return Err(OpError::Invalid(
                    "environment must be ready and belong to this project".into(),
                ));
            }
            Ok((environment, Vec::new()))
        }
        Prepared::Inherit(id) => {
            let environment = database.environment(&id).await?;
            if environment.status != EnvironmentStatus::Ready {
                return Err(OpError::Invalid(
                    "its folder is not ready; restore it with kg environment restore".into(),
                ));
            }
            Ok((environment, Vec::new()))
        }
        Prepared::Checkout(path) => {
            let project_id = project.id.clone();
            database
                .call(move |store| {
                    if let Some(environment) =
                        store
                            .environments(&project_id)?
                            .into_iter()
                            .find(|environment| {
                                environment.provider == Provider::Project
                                    && environment.path == path
                                    && environment.status == EnvironmentStatus::Ready
                            })
                    {
                        return Ok((environment, Vec::new()));
                    }
                    let environment = Environment {
                        id: EnvironmentId(id("env")),
                        project_id,
                        path,
                        status: EnvironmentStatus::Ready,
                        provider: Provider::Project,
                        branch: None,
                        base_branch: None,
                        retire_at: None,
                        error: None,
                    };
                    store.put_environment(&environment)?;
                    Ok((environment, Vec::new()))
                })
                .await
        }
        Prepared::Managed(done) => {
            let environment = database.put_environment(done.environment).await?;
            Ok((environment, done.notices))
        }
    }
}
