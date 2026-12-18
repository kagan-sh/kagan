use std::path::PathBuf;

use clap::{
    Args, ValueEnum,
    builder::{StringValueParser, TypedValueParser},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{InteractionOption, Link, PluginId, ProjectId, ThreadId, Visibility};

use super::super::{EnvironmentSpec, environment::environment_spec, json};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Args)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    #[arg(long, env = "KG_PROJECT_ID")]
    pub project_id: ProjectId,
    /// The program to run, such as `claude`, `codex`, or a command the person types. Words split on spaces; single or double quotes keep spaces together
    #[arg(long)]
    pub program: String,
    /// What runs the program: a terminal, or the agent's own ACP connection on its stdin and stdout
    #[arg(long, value_enum, default_value = "terminal")]
    pub link: Link,
    #[arg(long)]
    pub title: Option<String>,
    /// project-default, `project-on:checkout:<branch>`, `project-on:new:<base>`, personal, `worktree[:<base>[:<branch>]]`, or `reuse:<environment-id>`
    #[arg(long, value_parser = environment_spec, default_value = "worktree")]
    pub environment: EnvironmentSpec,
    #[arg(long, value_enum)]
    #[serde(default)]
    pub visibility: Option<Visibility>,
    #[arg(long)]
    #[serde(default)]
    pub parent_thread_id: Option<ThreadId>,
    /// With a parent, record no outcome for it and type no note into its terminal when this thread's turn ends, asks the person, exits or fails
    #[arg(long)]
    #[serde(default)]
    pub quiet: bool,
    #[arg(long)]
    #[serde(default)]
    pub lifecycle_owner_thread_id: Option<ThreadId>,
    /// One of the agent's own options to set before its first message, as id=value such as
    /// `model=...` or `effort=...`; repeat for each. A value the agent does not offer fails the run
    #[arg(long = "option", value_name = "ID=VALUE", value_parser = parse_choice)]
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<OptionChoice>,
    /// The first prompt for a chat thread, sent after its options; a terminal thread refuses it
    #[arg(long, conflicts_with = "prompt_file")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    /// Read the first prompt from this path, or `-` for stdin
    #[arg(long, value_name = "PATH")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_file: Option<PathBuf>,
    #[command(flatten)]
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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Args)]
#[serde(rename_all = "camelCase")]
pub struct Metadata {
    /// The plugin whose metadata this is
    #[arg(
        long = "plugin-id",
        id = "metadata_plugin",
        value_name = "PLUGIN_ID",
        required = false,
        requires = "metadata_value"
    )]
    pub plugin_id: PluginId,
    /// The metadata as JSON
    #[arg(
        long = "metadata",
        id = "metadata_value",
        value_name = "JSON",
        required = false,
        requires = "metadata_plugin",
        value_parser = StringValueParser::new().map(json)
    )]
    pub value: Value,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ValueEnum)]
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
/// The most bytes a paste, a send, a steer, a queued edit, an input, a report or a browser fill carries.
pub const TEXT_MAX: usize = 1024 * 1024;

fn split_kv(raw: &str, trim: bool, usage: &'static str) -> Result<(String, String), &'static str> {
    let (key, value) = raw.split_once('=').ok_or(usage)?;
    let (key, value) = if trim {
        (key.trim(), value.trim())
    } else {
        (key, value)
    };
    if key.is_empty() || value.is_empty() {
        return Err(usage);
    }
    Ok((key.to_owned(), value.to_owned()))
}

pub(super) fn parse_option(raw: &str) -> Result<InteractionOption, &'static str> {
    let (id, label) = split_kv(raw, false, "an option is id=label")?;
    Ok(InteractionOption {
        id,
        label,
        description: None,
        role: None,
    })
}

pub(super) fn parse_detail(raw: &str) -> Result<(String, String), &'static str> {
    split_kv(raw, false, "a description is id=text")
}

pub(in crate::op) fn parse_choice(raw: &str) -> Result<OptionChoice, &'static str> {
    let (id, value) = split_kv(raw, true, "an option is id=value")?;
    Ok(OptionChoice { id, value })
}

#[cfg(test)]
mod tests {
    use super::{InteractionOption, OptionChoice, parse_choice, parse_option};

    #[test]
    fn an_option_is_a_nonempty_id_and_label() {
        assert_eq!(
            parse_option("allow=Allow once"),
            Ok(InteractionOption {
                id: "allow".into(),
                label: "Allow once".into(),
                description: None,
                role: None,
            })
        );
        for raw in ["allow", "=label", "id=", "="] {
            assert_eq!(parse_option(raw), Err("an option is id=label"), "{raw:?}");
        }
    }

    #[test]
    fn a_run_option_is_a_nonempty_id_and_value() {
        assert_eq!(
            parse_choice("model = opencode-go/deepseek-v4.1-flash"),
            Ok(OptionChoice {
                id: "model".into(),
                value: "opencode-go/deepseek-v4.1-flash".into(),
            })
        );
        for raw in ["model", "=opus", "model=", "="] {
            assert_eq!(parse_choice(raw), Err("an option is id=value"), "{raw:?}");
        }
    }
}
