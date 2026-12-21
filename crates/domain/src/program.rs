use crate::ThreadOptionValue;

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The agent programs kagan knows by name, with the label people know them by. The picker offers one that is on the PATH under this exact command name.
pub const KNOWN_PROGRAMS: &[(&str, &str)] = &[
    ("claude", "Claude Code"),
    ("codex", "Codex"),
    ("agy", "Antigravity CLI"),
    ("opencode", "OpenCode"),
    ("pi", "Pi"),
    ("amp", "Amp"),
    ("aider", "Aider"),
    ("goose", "Goose"),
    ("qwen", "Qwen Code"),
    ("copilot", "GitHub Copilot CLI"),
    ("grok", "Grok"),
    ("droid", "Droid"),
    ("kimi", "Kimi"),
    ("cline", "Cline"),
];

/// The folder, under the user's home, that a known program's installer puts it in by default. A program there is found even when that folder is not on the login `PATH`.
pub const PROGRAM_INSTALL_FOLDERS: &[(&str, &str)] = &[
    ("opencode", ".opencode/bin"),
    ("grok", ".local/bin"),
    ("goose", ".local/bin"),
    ("amp", ".amp/bin"),
    ("agy", ".local/bin"),
];

/// The command name of each agent kagan bundles a mark for, and the mark's path in its assets.
pub const AGENT_MARKS: &[(&str, &str)] = &[
    ("claude", "agents/claude.svg"),
    ("codex", "agents/codex.svg"),
    ("copilot", "agents/copilot.svg"),
    ("opencode", "agents/opencode.svg"),
    ("grok", "agents/grok.svg"),
    ("kimi", "agents/kimi.svg"),
    ("agy", "agents/antigravity.svg"),
];

/// The protocol a program speaks that lets kagan open it as a chat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatProtocol {
    Acp,
    PiRpc,
}

/// How a known agent is run as a chat and which protocol it speaks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChatCommand {
    pub program: &'static str,
    pub args: &'static [&'static str],
    pub protocol: ChatProtocol,
}

/// An npm package kagan can run a chat agent through, with the version range it accepts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NpmAdapter {
    pub package: &'static str,
    pub floor: &'static str,
    pub max_major_exclusive: u64,
}

impl NpmAdapter {
    /// The semver range this adapter accepts, as text.
    #[must_use]
    pub fn requirement(&self) -> String {
        format!(">={} <{}.0.0", self.floor, self.max_major_exclusive)
    }

    /// Whether `version` is a release in the adapter's range, without prerelease or build metadata.
    #[must_use]
    pub fn accepts(&self, version: &str) -> bool {
        if version.contains('+') {
            return false;
        }
        let Ok(version) = crate::semver::Version::parse(version) else {
            return false;
        };
        let Ok(floor) = crate::semver::Version::parse(self.floor) else {
            return false;
        };
        !version.is_prerelease() && version >= floor && version.major < self.max_major_exclusive
    }
}

const NPM_ADAPTERS: &[(&str, NpmAdapter)] = &[
    (
        "claude",
        NpmAdapter {
            package: "@agentclientprotocol/claude-agent-acp",
            floor: "0.119.0",
            max_major_exclusive: 1,
        },
    ),
    (
        "codex",
        NpmAdapter {
            package: "@agentclientprotocol/codex-acp",
            floor: "2.10.0",
            max_major_exclusive: 3,
        },
    ),
];

/// The npm adapter a known agent runs through, if it runs through one.
#[must_use]
pub fn npm_adapter(stem: &str) -> Option<NpmAdapter> {
    NPM_ADAPTERS
        .iter()
        .find(|(known, _)| *known == stem)
        .map(|(_, adapter)| *adapter)
}

/// The chat command of each known agent that opens as a chat.
pub const CHAT_COMMANDS: &[(&str, ChatCommand)] = &[
    (
        "claude",
        ChatCommand {
            program: "npx",
            args: &["-y", "@agentclientprotocol/claude-agent-acp@0.119.0"],
            protocol: ChatProtocol::Acp,
        },
    ),
    (
        "codex",
        ChatCommand {
            program: "npx",
            args: &["-y", "@agentclientprotocol/codex-acp@2.10.0"],
            protocol: ChatProtocol::Acp,
        },
    ),
    (
        "agy",
        ChatCommand {
            program: "agy",
            args: &["acp"],
            protocol: ChatProtocol::Acp,
        },
    ),
    (
        "kimi",
        ChatCommand {
            program: "kimi",
            args: &["acp"],
            protocol: ChatProtocol::Acp,
        },
    ),
    (
        "opencode",
        ChatCommand {
            program: "opencode",
            args: &["acp"],
            protocol: ChatProtocol::Acp,
        },
    ),
    (
        "pi",
        ChatCommand {
            program: "pi",
            args: &["--mode", "rpc"],
            protocol: ChatProtocol::PiRpc,
        },
    ),
];

fn stem(line: &str) -> Option<String> {
    let (command, _) = split_program(line).ok()?;
    Some(
        Path::new(&command)
            .file_stem()?
            .to_string_lossy()
            .into_owned(),
    )
}

/// The chat command of the agent `line` runs; a path or extension is dropped.
#[must_use]
pub fn chat_command(line: &str) -> Option<ChatCommand> {
    let stem = stem(line)?;
    CHAT_COMMANDS
        .iter()
        .find(|(known, _)| *known == stem)
        .map(|(_, command)| *command)
}

/// The [`AGENT_MARKS`] entry of the agent `line` runs; a path or extension is dropped.
#[must_use]
pub fn agent_mark(line: &str) -> Option<(&'static str, &'static str)> {
    let stem = stem(line)?;
    AGENT_MARKS
        .iter()
        .copied()
        .find(|(known, _)| *known == stem)
}

/// The short name a person knows a program by: its known label, else its file name.
#[must_use]
pub fn program_label(line: &str) -> String {
    let Some(stem) = stem(line).or_else(|| split_program(line).ok().map(|(command, _)| command))
    else {
        return line.to_owned();
    };
    KNOWN_PROGRAMS
        .iter()
        .find(|(known, _)| *known == stem)
        .map_or(stem, |(_, label)| (*label).into())
}

/// The known programs the picker lists even when they are not installed.
pub const LISTED_WHEN_MISSING: &[&str] = &["claude", "codex"];

/// Where a program was found in the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProgramSource {
    Known,
    Shell,
    Saved,
}

/// The longest name a saved program can have, in characters.
pub const SAVED_NAME_MAX: usize = 40;

/// A program line the person saved under a short name, such as "Claude, careful".
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedProgram {
    pub name: String,
    pub line: String,
    pub pinned: bool,
    /// Whether this program opens as a chat.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub acp: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<PathBuf>,
}

pub const SAVED_ICON_MAX_BYTES: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SavedNameError {
    #[error("a saved program needs a name")]
    Empty,
    #[error("a saved program name is at most {max} characters")]
    TooLong { max: usize },
    #[error("a saved program name has no control or bidi characters")]
    Unsafe,
}

/// The name a saved program is kept under: trimmed, not empty, at most [`SAVED_NAME_MAX`]
/// characters, and free of control characters.
///
/// # Errors
///
/// The name is empty, longer than [`SAVED_NAME_MAX`], or holds a control character.
pub fn saved_name(name: &str) -> Result<String, SavedNameError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(SavedNameError::Empty);
    }
    if name.chars().count() > SAVED_NAME_MAX {
        return Err(SavedNameError::TooLong {
            max: SAVED_NAME_MAX,
        });
    }
    if name.chars().any(crate::unsafe_char) {
        return Err(SavedNameError::Unsafe);
    }
    Ok(name.to_owned())
}

/// A program a new thread can run. `command` is the text `--program` takes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Program {
    pub command: String,
    pub label: String,
    pub source: ProgramSource,
    pub path: Option<PathBuf>,
    pub version: Option<String>,
    /// Only a saved program can be pinned. A pinned one is listed first among the saved ones.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    /// Whether this program opens as a chat.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub acp: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<PathBuf>,
}

impl Program {
    #[must_use]
    pub fn installed(&self) -> bool {
        self.path.is_some()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderCatalog {
    pub command: String,
    pub label: String,
    pub models: Vec<ThreadOptionValue>,
}

/// The programs in the order the window shows them, and the one a new thread starts with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgramList {
    pub programs: Vec<Program>,
    pub default: Option<String>,
}

impl ProgramList {
    /// The first installed known agent, in the order the picker lists them. A shell or a saved program is never an agent.
    #[must_use]
    pub fn agent(&self) -> Option<&Program> {
        self.programs
            .iter()
            .find(|program| program.source == ProgramSource::Known && program.installed())
    }
}

/// Why a program line cannot be split into a command and its arguments.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SplitProgramError {
    #[error("program has an unfinished quote")]
    UnfinishedQuote,
    #[error("program is empty")]
    Empty,
}

/// The program named by `line`: words split on spaces, where single or double quotes keep spaces
/// together. A backslash is an ordinary character, so Windows paths work unquoted.
///
/// # Errors
///
/// The line has an unfinished quote, or no program name.
pub fn split_program(line: &str) -> Result<(String, Vec<String>), SplitProgramError> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quote = None;
    for ch in line.chars() {
        match quote {
            Some(closing) if ch == closing => quote = None,
            None if ch == '\'' || ch == '"' => {
                quote = Some(ch);
                word.get_or_insert_default();
            }
            None if ch.is_whitespace() => words.extend(word.take()),
            _ => word.get_or_insert_default().push(ch),
        }
    }
    if quote.is_some() {
        return Err(SplitProgramError::UnfinishedQuote);
    }
    words.extend(word);
    let mut words = words.into_iter();
    let name = words.next().ok_or(SplitProgramError::Empty)?;
    if name.is_empty() {
        return Err(SplitProgramError::Empty);
    }
    Ok((name, words.collect()))
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::{
        AGENT_MARKS, CHAT_COMMANDS, KNOWN_PROGRAMS, NPM_ADAPTERS, PROGRAM_INSTALL_FOLDERS,
        SAVED_NAME_MAX, SplitProgramError, agent_mark, program_label, saved_name, split_program,
    };

    #[test]
    fn antigravity_is_named_and_gemini_is_no_longer_known() {
        assert_eq!(program_label("agy"), "Antigravity CLI");
        assert_eq!(
            program_label("agy --model gemini-4-neon-medium"),
            "Antigravity CLI"
        );
        assert_eq!(program_label("gemini"), "gemini");
        assert_eq!(program_label("/usr/local/bin/gemini --yolo"), "gemini");
        assert_eq!(agent_mark("agy"), Some(("agy", "agents/antigravity.svg")));
        assert_eq!(agent_mark("gemini"), None);
    }

    #[test]
    fn an_agent_is_found_by_its_command_alone() {
        let claude = Some(("claude", "agents/claude.svg"));
        assert_eq!(agent_mark("claude"), claude);
        assert_eq!(agent_mark("claude --model x --api-key y"), claude);
        assert_eq!(
            agent_mark("/usr/local/bin/codex"),
            Some(("codex", "agents/codex.svg"))
        );
        assert_eq!(
            agent_mark("'/opt/my tools/grok' -p"),
            Some(("grok", "agents/grok.svg"))
        );
    }

    #[test]
    fn grok_is_known_and_cursor_agent_is_not() {
        assert_eq!(program_label("grok"), "Grok");
        assert_eq!(agent_mark("grok"), Some(("grok", "agents/grok.svg")));
        assert_eq!(program_label("cursor-agent"), "cursor-agent");
        assert_eq!(agent_mark("cursor-agent"), None);
        assert_eq!(program_label("agent"), "agent");
    }

    #[test]
    fn a_shell_an_unmarked_program_or_a_bad_line_has_no_agent() {
        assert_eq!(agent_mark("bash"), None);
        assert_eq!(agent_mark("aider"), None);
        assert_eq!(agent_mark("my-tool --flag claude"), None);
        assert_eq!(agent_mark("'claude"), None);
        assert_eq!(agent_mark(""), None);
    }

    #[test]
    fn every_marked_agent_is_a_known_program() {
        assert!(
            AGENT_MARKS
                .iter()
                .all(|(agent, _)| KNOWN_PROGRAMS.iter().any(|(known, _)| known == agent))
        );
    }

    #[test]
    fn a_saved_name_is_trimmed_and_bounded() {
        assert_eq!(
            saved_name("  Claude, careful  "),
            Ok("Claude, careful".into())
        );
        assert!(saved_name("   ").is_err());
        assert!(saved_name("a\tb").is_err());
        assert!(saved_name(&"x".repeat(SAVED_NAME_MAX)).is_ok());
        assert!(saved_name(&"x".repeat(SAVED_NAME_MAX + 1)).is_err());
    }

    #[test]
    fn every_install_folder_names_a_known_program() {
        assert!(
            PROGRAM_INSTALL_FOLDERS
                .iter()
                .all(|(command, _)| { KNOWN_PROGRAMS.iter().any(|(known, _)| known == command) })
        );
    }

    #[test]
    fn every_npm_adapter_floor_matches_its_chat_command() {
        for (stem, adapter) in NPM_ADAPTERS {
            let command = CHAT_COMMANDS
                .iter()
                .find(|(known, _)| known == stem)
                .map_or_else(
                    || panic!("no chat command for {stem}"),
                    |(_, command)| command,
                );
            let pinned = format!("{}@{}", adapter.package, adapter.floor);
            assert!(
                command.args.contains(&pinned.as_str()),
                "{stem} does not pin {pinned}"
            );
        }
    }

    #[test]
    fn a_program_line_splits_on_spaces_and_keeps_quoted_words_together() {
        assert_eq!(
            split_program("claude --model 'fast model' \"two words\""),
            Ok((
                "claude".into(),
                vec!["--model".into(), "fast model".into(), "two words".into()]
            ))
        );
    }

    #[test]
    fn a_program_line_refuses_an_unfinished_quote_or_an_empty_program() {
        assert_eq!(
            split_program("'claude"),
            Err(SplitProgramError::UnfinishedQuote)
        );
        assert_eq!(split_program("  "), Err(SplitProgramError::Empty));
        assert_eq!(split_program("\"\""), Err(SplitProgramError::Empty));
    }

    proptest! {
        #[test]
        fn quoted_words_round_trip(words in prop::collection::vec("[^\"\\\\]{1,24}", 1..6)) {
            let line = words
                .iter()
                .map(|word| format!("\"{word}\""))
                .collect::<Vec<_>>()
                .join(" ");
            let (name, args) = split_program(&line).expect("quoted words");
            prop_assert_eq!(name, words[0].clone());
            prop_assert_eq!(args, words[1..].to_vec());
        }

        #[test]
        fn plain_words_round_trip(words in prop::collection::vec("[A-Za-z0-9._/:-]{1,24}", 1..6)) {
            let line = words.join(" ");
            let (name, args) = split_program(&line).expect("plain words");
            prop_assert_eq!(name, words[0].clone());
            prop_assert_eq!(args, words[1..].to_vec());
        }
    }
}
