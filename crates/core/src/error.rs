use kg_domain::OpError;

pub(crate) fn id(prefix: &str) -> String {
    format!("{prefix}_{}", uuid::Uuid::new_v4().simple())
}

pub(crate) fn closed(error: impl std::fmt::Display) -> OpError {
    OpError::Failed(error.to_string())
}

pub(crate) fn missing(what: &str, id: &impl std::fmt::Display) -> OpError {
    OpError::NotFound(format!("{what} {id} not found"))
}
