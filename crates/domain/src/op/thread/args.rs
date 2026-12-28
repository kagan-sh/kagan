use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::op::EnvironmentSpec;
use crate::{Link, PluginId, ProjectId, ThreadId, Visibility};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    pub project_id: ProjectId,
    pub program: String,
    pub link: Link,
    pub title: Option<String>,
    pub environment: EnvironmentSpec,
    #[serde(default)]
    pub visibility: Option<Visibility>,
    #[serde(default)]
    pub parent_thread_id: Option<ThreadId>,
    #[serde(default)]
    pub quiet: bool,
    #[serde(default)]
    pub lifecycle_owner_thread_id: Option<ThreadId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<OptionChoice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_file: Option<PathBuf>,
    #[serde(default)]
    pub metadata: Option<Metadata>,
}

/// One of an agent's own options, as the caller names its id and the value the agent offers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OptionChoice {
    pub id: String,
    pub value: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Metadata {
    pub plugin_id: PluginId,
    pub value: Value,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Order {
    Asc,
    Desc,
}

/// A branch name taken from a thread title: lowercase, hyphenated, at most 48 characters.
#[must_use]
pub fn branch_slug(title: &str) -> String {
    let mut slug = String::new();
    let mut dash = false;
    for ch in title.chars() {
        if slug.len() >= 48 {
            break;
        }
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            dash = false;
        } else if !dash && !slug.is_empty() {
            slug.push('-');
            dash = true;
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    slug
}

/// Whether git accepts `name` as a branch name.
#[must_use]
pub fn valid_branch(name: &str) -> bool {
    let bytes = name.as_bytes();
    let lock = |part: &str| {
        let tail = part.as_bytes();
        tail.len() >= 5 && tail[tail.len() - 5..].eq_ignore_ascii_case(b".lock")
    };
    !name.is_empty()
        && !name.eq_ignore_ascii_case("HEAD")
        && name != "@"
        && !name.starts_with('-')
        && !name.starts_with('/')
        && !name.ends_with('/')
        && !name.ends_with('.')
        && name
            .split('/')
            .all(|part| !part.starts_with('.') && !lock(part))
        && !name.contains("//")
        && !name.contains("..")
        && !name.contains("@{")
        && !bytes.iter().any(|byte| {
            byte.is_ascii_control()
                || matches!(byte, b' ' | b'~' | b'^' | b':' | b'\\' | b'?' | b'*' | b'[')
        })
}

/// Why a wait returned. `kg thread wait` prints these words, and so does the plugin API.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WaitOutcome {
    Waiting,
    Exited,
    Failed,
    NotBusy,
    Timeout,
}

impl std::fmt::Display for WaitOutcome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Waiting => "waiting",
            Self::Exited => "exited",
            Self::Failed => "failed",
            Self::NotBusy => "not-busy",
            Self::Timeout => "timeout",
        })
    }
}

/// The most threads `kg thread search` returns. Its help and the refusal name this number.
pub const SEARCH_LIMIT: u32 = 200;
pub const MAX_THREAD_HIERARCHY_DEPTH: usize = 4;
/// How many threads `kg thread search` and the window return when no limit is given.
pub const SEARCH_DEFAULT: u32 = 50;
/// How many events an `Events` read returns when it names no limit.
pub const EVENTS_PAGE: u32 = 200;
/// The most events an `Events` read returns unless it asks for all of them.
pub const EVENTS_PAGE_MAX: u32 = 1000;
/// The longest search text, in characters. Its refusal names this number.
pub const SEARCH_TEXT_MAX: usize = 256;
