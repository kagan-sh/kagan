use std::path::PathBuf;

use kg_domain::{Environment, EnvironmentId, EnvironmentStatus};

use crate::host::database::Result;

pub(crate) enum Prepared {
    Reuse(EnvironmentId),
    Inherit(EnvironmentId),
    Checkout(PathBuf),
    Managed(Provisioned),
}

pub(crate) struct Provisioned {
    pub(crate) environment: Environment,
    pub(crate) notices: Vec<String>,
}

pub(crate) struct Retirement {
    pub(crate) environment: Environment,
    pub(crate) project: PathBuf,
}

pub(crate) async fn canonical(path: PathBuf, runtime: &crate::runtime::Runtime) -> Result<PathBuf> {
    Ok(runtime
        .spawn_blocking(move || dunce::canonicalize(path))
        .await?)
}

pub(crate) fn make_ready(environment: &mut Environment) -> std::io::Result<()> {
    environment.path = dunce::canonicalize(&environment.path)?;
    environment.status = EnvironmentStatus::Ready;
    environment.retire_at = None;
    environment.error = None;
    Ok(())
}
