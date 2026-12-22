use std::time::{SystemTime, UNIX_EPOCH};

use kg_domain::OpError;

pub(crate) fn now() -> kg_domain::Timestamp {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    kg_domain::Timestamp(i64::try_from(millis).unwrap_or(i64::MAX))
}

pub(crate) fn id(prefix: &str) -> String {
    format!("{prefix}_{}", uuid::Uuid::new_v4().simple())
}
pub(crate) fn closed(error: impl std::fmt::Display) -> OpError {
    OpError::Failed(error.to_string())
}
pub(crate) fn missing(what: &str, id: &impl std::fmt::Display) -> OpError {
    OpError::NotFound(format!("{what} {id} not found"))
}
