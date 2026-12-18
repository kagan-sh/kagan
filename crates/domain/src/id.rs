use std::{convert::Infallible, fmt, num::ParseIntError, str::FromStr};

use serde::{Deserialize, Serialize};

macro_rules! ids {
    ($($name:ident),+) => {$(
        #[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub String);

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl FromStr for $name {
            type Err = Infallible;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                Ok(Self(s.to_owned()))
            }
        }
    )+};
}

ids!(
    ProjectId,
    EnvironmentId,
    ThreadId,
    SectionId,
    PendingInteractionId,
    PluginId,
    AutomationId,
    SavedPromptId,
    PreviewId
);

impl ProjectId {
    #[must_use]
    pub fn personal() -> Self {
        Self("personal".into())
    }
}

impl PluginId {
    /// Whether this is reverse-DNS, as `dev.example.name`: lowercase letters, digits and inner
    /// dashes in two or more labels. It names the plugin's folder, so nothing else is allowed.
    #[must_use]
    pub fn valid(&self) -> bool {
        let labels: Vec<&str> = self.0.split('.').collect();
        labels.len() >= 2
            && labels.iter().all(|label| {
                !label.is_empty()
                    && !label.starts_with('-')
                    && !label.ends_with('-')
                    && label.bytes().all(|byte| {
                        byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-'
                    })
            })
    }
}

impl ThreadId {
    #[must_use]
    pub fn plain(&self) -> bool {
        plain_identifier(&self.0)
    }
}

impl SavedPromptId {
    #[must_use]
    pub fn plain(&self) -> bool {
        plain_identifier(&self.0)
    }
}

#[must_use]
fn plain_identifier(value: &str) -> bool {
    let mut chars = value.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    value.len() <= 128
        && first.is_ascii_alphanumeric()
        && chars.all(|character| {
            character.is_ascii_alphanumeric() || character == '_' || character == '-'
        })
}

/// The longest conversation id an agent may have, in bytes.
pub const CONVERSATION_MAX: usize = 256;

/// Why a conversation id is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ConversationError {
    #[error("a conversation id is empty")]
    Empty,
    #[error("a conversation id is longer than {CONVERSATION_MAX} bytes")]
    TooLong,
    #[error("a conversation id has a control character")]
    Control,
    #[error("a conversation id starts with a flag")]
    Flag,
    #[error("a conversation id reads as a path")]
    Path,
}

/// A conversation's id: the one kagan gives an agent at its first start, or the id an agent gives
/// its own session.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(transparent)]
pub struct Conversation(String);

impl Conversation {
    #[must_use]
    pub fn fresh() -> Self {
        Self(uuid::Uuid::new_v4().hyphenated().to_string())
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for Conversation {
    type Err = ConversationError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if s.is_empty() {
            return Err(ConversationError::Empty);
        }
        if s.len() > CONVERSATION_MAX {
            return Err(ConversationError::TooLong);
        }
        if s.chars().any(char::is_control) {
            return Err(ConversationError::Control);
        }
        if s.starts_with('-') {
            return Err(ConversationError::Flag);
        }
        if s.contains(['/', '\\']) || s.contains("..") {
            return Err(ConversationError::Path);
        }
        Ok(Self(s.to_owned()))
    }
}

impl<'de> Deserialize<'de> for Conversation {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        deserialize_parsed(deserializer)
    }
}

pub(crate) fn deserialize_parsed<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: FromStr,
    T::Err: fmt::Display,
{
    String::deserialize(deserializer)?
        .parse()
        .map_err(serde::de::Error::custom)
}

impl fmt::Display for Conversation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Milliseconds since the Unix epoch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Timestamp(pub i64);

impl FromStr for Timestamp {
    type Err = ParseIntError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        s.parse().map(Self)
    }
}
