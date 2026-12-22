use std::path::PathBuf;

use kg_domain::{Environment, EnvironmentId};

pub(crate) enum Prepared {
    Reuse(EnvironmentId),
    Inherit(EnvironmentId),
    Checkout(PathBuf),
    Managed(Provisioned),
}

pub(crate) struct Provisioned {
    pub(crate) environment: Environment,
    pub(super) notices: Vec<String>,
}
