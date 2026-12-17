use thiserror::Error;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScriptErrorKind {
    Budget,
    Memory,
    Stack,
    Module,
    Config,
    Thrown,
}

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

impl ScriptError {
    #[must_use]
    pub fn kind(&self) -> ScriptErrorKind {
        match self {
            ScriptError::Budget => ScriptErrorKind::Budget,
            ScriptError::Memory => ScriptErrorKind::Memory,
            ScriptError::Stack => ScriptErrorKind::Stack,
            ScriptError::Module { .. } => ScriptErrorKind::Module,
            ScriptError::Config { .. } => ScriptErrorKind::Config,
            ScriptError::Thrown { .. } => ScriptErrorKind::Thrown,
        }
    }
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
