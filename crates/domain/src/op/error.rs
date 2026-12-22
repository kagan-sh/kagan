use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum OpError {
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    Failed(String),
    #[error("{0}")]
    SetupChanged(String),
    #[error("{0}")]
    Changed(String),
    #[error("{0}")]
    Full(String),
    /// A keymap chord is already bound to the named action.
    #[error("the chord is already bound to {0}")]
    Conflict(String),
}

impl From<std::io::Error> for OpError {
    fn from(error: std::io::Error) -> Self {
        Self::Failed(error.to_string())
    }
}

impl From<serde_json::Error> for OpError {
    fn from(error: serde_json::Error) -> Self {
        Self::Failed(error.to_string())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum ErrorKind {
    NotFound,
    Invalid,
    Failed,
    SetupChanged,
    Changed,
    Full,
    Conflict,
}

#[derive(Serialize, Deserialize)]
struct ErrorBody<M> {
    kind: ErrorKind,
    message: M,
}

#[derive(Serialize, Deserialize)]
struct Wire<M> {
    error: ErrorBody<M>,
}

impl Serialize for OpError {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let (kind, message) = match self {
            Self::NotFound(message) => (ErrorKind::NotFound, message.as_str()),
            Self::Invalid(message) => (ErrorKind::Invalid, message.as_str()),
            Self::Failed(message) => (ErrorKind::Failed, message.as_str()),
            Self::SetupChanged(message) => (ErrorKind::SetupChanged, message.as_str()),
            Self::Changed(message) => (ErrorKind::Changed, message.as_str()),
            Self::Full(message) => (ErrorKind::Full, message.as_str()),
            Self::Conflict(message) => (ErrorKind::Conflict, message.as_str()),
        };
        Wire {
            error: ErrorBody { kind, message },
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for OpError {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let Wire {
            error: ErrorBody { kind, message },
        } = Wire::<String>::deserialize(deserializer)?;
        Ok(match kind {
            ErrorKind::NotFound => Self::NotFound(message),
            ErrorKind::Invalid => Self::Invalid(message),
            ErrorKind::Failed => Self::Failed(message),
            ErrorKind::SetupChanged => Self::SetupChanged(message),
            ErrorKind::Changed => Self::Changed(message),
            ErrorKind::Full => Self::Full(message),
            ErrorKind::Conflict => Self::Conflict(message),
        })
    }
}

#[derive(Serialize)]
struct InvalidWire<'a> {
    error: InvalidBody<'a>,
}

#[derive(Serialize)]
struct InvalidBody<'a> {
    kind: &'static str,
    message: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    hint: Option<&'a str>,
}

#[must_use]
pub fn invalid_json(message: &str, hint: &str) -> String {
    let hint = (!hint.is_empty()).then_some(hint);
    serde_json::to_string(&InvalidWire {
        error: InvalidBody {
            kind: "invalid",
            message,
            hint,
        },
    })
    .unwrap_or_else(|_| {
        "{\"error\":{\"kind\":\"invalid\",\"message\":\"could not format the error\"}}".to_owned()
    })
}
