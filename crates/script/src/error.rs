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

#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("{message}")]
pub struct HostError {
    message: String,
    kind: Option<&'static str>,
}

impl HostError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            kind: None,
        }
    }

    #[must_use]
    pub fn with_kind(mut self, kind: &'static str) -> Self {
        self.kind = Some(kind);
        self
    }

    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }

    #[must_use]
    pub fn kind(&self) -> Option<&'static str> {
        self.kind
    }
}

impl From<String> for HostError {
    fn from(message: String) -> Self {
        Self::new(message)
    }
}

impl From<&str> for HostError {
    fn from(message: &str) -> Self {
        Self::new(message)
    }
}
