use thiserror::Error;

/// Why a script entry or host call failed.
#[derive(Debug, Error)]
pub enum ScriptError {
    #[error("a script ran longer than its time budget")]
    Budget,
    #[error("a script ran out of memory")]
    Memory,
    #[error("a script exceeded the stack limit")]
    Stack,
    #[error("{}", module_message(.specifier))]
    Module { specifier: String },
    #[error("{message}")]
    Config { message: String },
    #[error("{message}")]
    Thrown {
        message: String,
        stack: Option<String>,
    },
}

pub(crate) fn module_message(specifier: &str) -> String {
    if specifier.starts_with("gpui-") {
        format!(
            "cannot import module `{specifier}`. Made for kagan's old plugin UI. \
             Update it to a version for kagan 0.27.0 or later."
        )
    } else {
        format!("cannot import module `{specifier}`")
    }
}
