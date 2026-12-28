use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ConfigOp {
    Get {
        key: String,
    },
    Set {
        key: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<Value>,
    },
    Clear {
        key: String,
    },
}

// A value may be a secret, so a debug print never shows it.
impl std::fmt::Debug for ConfigOp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Get { key } => f.debug_struct("Get").field("key", key).finish(),
            Self::Set { key, value } => f
                .debug_struct("Set")
                .field("key", key)
                .field("value", &value.as_ref().map(|_| "<hidden>"))
                .finish(),
            Self::Clear { key } => f.debug_struct("Clear").field("key", key).finish(),
        }
    }
}
