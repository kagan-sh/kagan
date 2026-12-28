use kg_domain::{KeyPlatform, OpError};
use serde::{Deserialize, Serialize};

use crate::Result;

pub(crate) const BINDINGS: &str = "$hotkeys";

pub(crate) const DESCRIPTION_CAP: usize = 200;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CommandKind {
    #[default]
    Action,
    Toggle,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CommandWhen {
    #[default]
    Always,
    Thread,
    Project,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each placement flag is an independent manifest key"
)]
pub(crate) struct Command {
    pub(crate) id: String,
    pub(crate) title: String,
    #[serde(default)]
    pub(crate) kind: CommandKind,
    #[serde(default)]
    pub(crate) description: Option<String>,
    #[serde(default)]
    pub(crate) icon: Option<String>,
    #[serde(default)]
    pub(crate) key: Option<String>,
    #[serde(default)]
    pub(crate) when: CommandWhen,
    #[serde(default)]
    pub(crate) header: bool,
    #[serde(default)]
    pub(crate) menu: bool,
    #[serde(default)]
    pub(crate) prompt: bool,
    #[serde(default)]
    pub(crate) settings: bool,
}

pub(crate) fn checked_key(key: &str, platform: KeyPlatform) -> Result<String> {
    if key.trim().is_empty() {
        return Err(OpError::Invalid("key cannot be empty".into()));
    }
    key.split_whitespace()
        .map(|key| {
            kg_domain::parse_chord(key, platform)
                .map(|key| key.unparse(kg_domain::os(platform)))
                .map_err(|error| OpError::Invalid(error.to_string()))
        })
        .collect::<Result<Vec<_>>>()
        .map(|keys| keys.join(" "))
}
