use std::path::PathBuf;

use clap::{
    Args, Subcommand, ValueEnum,
    builder::{StringValueParser, TypedValueParser},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    AskField, Attachment, InteractionOption, Link, PluginId, ProjectId, ThreadId, ThreadNotify,
    Timestamp, Visibility,
};

use super::TurnOp;

use super::EnvironmentSpec;
use super::environment::environment_spec;
use super::json;
use super::terminal::{SelectMode, TerminalOp};

/// The thread commands that act on a thread's run or record, each naming it only with `--self`.
pub const OWN_THREAD: [&str; 5] = ["archive", "stop", "delete", "cancel", "move"];

#[must_use]
pub fn with_parent_clear(root: clap::Command) -> clap::Command {
    root.mut_subcommands(|command| {
        if command.get_name() != "thread" {
            return command;
        }
        command.mut_subcommands(|verb| {
            if verb.get_name() != "parent" {
                return verb;
            }
            verb.arg(
                clap::Arg::new("clear")
                    .long("clear")
                    .action(clap::ArgAction::SetTrue)
                    .help("Detach the thread from its parent"),
            )
        })
    })
}

/// Adds `--self` to those commands. The op `kg` sends always names a thread instead.
#[must_use]
pub fn with_self(root: clap::Command) -> clap::Command {
    root.mut_subcommands(|command| {
        if command.get_name() != "thread" {
            return command;
        }
        command.mut_subcommands(|verb| {
            if !OWN_THREAD.contains(&verb.get_name()) {
                return verb;
            }
            verb.arg(
                clap::Arg::new("self_thread")
                    .long("self")
                    .action(clap::ArgAction::SetTrue)
                    .help("Act on the thread that runs this command, from KG_THREAD_ID"),
            )
        })
    })
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Subcommand)]
#[serde(rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum ThreadOp {
    /// Show a thread
    Get {
        #[arg(env = "KG_THREAD_ID")]
        id: ThreadId,
    },
    /// List threads
    List {
        #[arg(long, alias = "project", env = "KG_PROJECT_ID")]
        project_id: Option<ProjectId>,
        #[arg(long)]
        archived: Option<bool>,
        #[arg(long)]
        limit: Option<u32>,
        #[arg(long)]
        before: Option<Timestamp>,
    },
    /// Start a thread that runs a program in its folder
    Run(Box<Run>),
    /// Stop the program (`--self` for the thread that runs it)
    Stop {
        /// The thread. Required unless `--self` is given
        #[arg(env = "KG_THREAD_ID")]
        id: ThreadId,
    },
    /// Cancel the agent's reply; an ACP thread's agent keeps running (`--self` for the thread that runs it)
    Cancel {
        /// The thread. Required unless `--self` is given
        #[arg(env = "KG_THREAD_ID")]
        id: ThreadId,
    },
    /// Type into the program's terminal, or send a prompt to a chat's agent
    Input {
        #[arg(env = "KG_THREAD_ID")]
        id: ThreadId,
        /// An extra terminal, by its number; the program's terminal when left out
        #[arg(long)]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        terminal: Option<u32>,
        text: String,
        /// Files to send with the prompt; a chat only
        #[arg(skip)]
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<Attachment>,
    },
    /// Resize the program's terminal
    Resize {
        #[arg(env = "KG_THREAD_ID")]
        id: ThreadId,
        /// An extra terminal, by its number; the program's terminal when left out
        #[arg(long)]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        terminal: Option<u32>,
        cols: u16,
        rows: u16,
    },
    /// The program's screen as ANSI escape sequences; use `--scrollback` for plain text
    Screen {
        #[arg(env = "KG_THREAD_ID")]
        id: ThreadId,
        /// An extra terminal, by its number; the program's terminal when left out
        #[arg(long)]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        terminal: Option<u32>,
        /// Every kept line, as plain text
        #[arg(long)]
        #[serde(default)]
        scrollback: bool,
        /// Last rows of that scrollback, from 1 to 10000. Refused without `--scrollback`
        #[arg(long)]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lines: Option<u32>,
    },
    /// Scroll the program's view back into its history, or forward with a negative count
    Scroll {
        #[arg(env = "KG_THREAD_ID")]
        id: ThreadId,
        /// An extra terminal, by its number; the program's terminal when left out
        #[arg(long)]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        terminal: Option<u32>,
        /// Lines up into the history; negative moves back down
        #[arg(allow_negative_numbers = true)]
        lines: i32,
    },
    /// Select text on the program's screen from a cell, counted from the top left
    Select {
        #[arg(env = "KG_THREAD_ID")]
        id: ThreadId,
        /// An extra terminal, by its number; the program's terminal when left out
        #[arg(long)]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        terminal: Option<u32>,
        mode: SelectMode,
        /// From the left, starting at 0
        column: u16,
        /// From the top, starting at 0
        row: u16,
        /// The right half of the cell
        #[arg(long)]
        right: bool,
    },
    /// The text selected on the program's screen
    Copy {
        #[arg(env = "KG_THREAD_ID")]
        id: ThreadId,
        /// An extra terminal, by its number; the program's terminal when left out
        #[arg(long)]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        terminal: Option<u32>,
    },
    /// Send mouse-report bytes to the program, as decimal byte values such as `27 91 77 32 128 33`. Unlike `input`, it keeps a scrolled view where it is.
    Report {
        #[arg(env = "KG_THREAD_ID")]
        id: ThreadId,
        /// An extra terminal, by its number; the program's terminal when left out
        #[arg(long)]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        terminal: Option<u32>,
        /// Decimal byte values, 0 to 255, in order
        bytes: Vec<u8>,
    },
    /// Paste text into the program, bracketed when the program asks for that
    Paste {
        #[arg(env = "KG_THREAD_ID")]
        id: ThreadId,
        /// An extra terminal, by its number; the program's terminal when left out
        #[arg(long)]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        terminal: Option<u32>,
        /// The text. Omit it when `--file` is set
        #[arg(required_unless_present = "file", conflicts_with = "file")]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        /// Read the paste from this path, or `-` for stdin
        #[arg(long, value_name = "PATH")]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        file: Option<String>,
    },
    /// Type text into the program and press Enter
    Send {
        #[arg(env = "KG_THREAD_ID")]
        id: ThreadId,
        /// The text. Omit it when `--file` is set
        #[arg(required_unless_present = "file", conflicts_with = "file")]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        /// Read the text from this path, or `-` for stdin
        #[arg(long, value_name = "PATH")]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        file: Option<PathBuf>,
    },
    /// Messages waiting for the agent's reply to end, in the order they send
    Queue {
        #[arg(env = "KG_THREAD_ID")]
        id: ThreadId,
    },
    /// Remove a waiting message, so it is never sent
    Unqueue {
        #[arg(env = "KG_THREAD_ID")]
        id: ThreadId,
        /// The message to remove, by its number in `thread queue`
        message: u64,
    },
    /// Change the text of a waiting message
    EditQueued {
        #[arg(env = "KG_THREAD_ID")]
        id: ThreadId,
        /// The message to change, by its number in `thread queue`
        message: u64,
        /// The text it sends instead
        text: String,
    },
    /// Send text now: cancel the agent's reply and send it as the next message. Without it, a send while the reply runs waits its turn
    Steer {
        #[arg(env = "KG_THREAD_ID")]
        id: ThreadId,
        /// The text to send now
        #[arg(required_unless_present = "message", conflicts_with = "message")]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        /// The waiting message to send now, by its number in `thread queue`
        #[arg(long, value_name = "ID")]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<u64>,
        /// Files to send with the text; a chat only
        #[arg(skip)]
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<Attachment>,
    },
    #[command(
        about = "Edit one of your sent chat messages and run it again from there. The replies after it leave the thread and the folder keeps every change they made. Offered only where the agent can fork before that message"
    )]
    EditSent {
        #[arg(env = "KG_THREAD_ID")]
        id: ThreadId,
        #[arg(help = "The message's seq, as `thread events` lists it")]
        seq: u64,
        #[arg(help = "The text it sends instead; its files go again unchanged")]
        text: String,
    },
    #[command(
        about = "Continue the conversation in a new thread in the same folder: the agent's own fork of it, up to the end of the reply at `--after`, or all of it"
    )]
    Continue {
        #[arg(env = "KG_THREAD_ID")]
        id: ThreadId,
        #[arg(
            long,
            help = "Any seq of the reply to continue after; the whole conversation when left out"
        )]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<u64>,
        #[arg(long, help = "The new thread's title")]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
    },
    /// Extra terminals: login shells in the thread's folder. To paste, type, or read an extra terminal (such as Terminal 1), pass `--terminal <N>` to `thread paste`, `thread input`, or `thread screen`
    #[command(subcommand)]
    Terminal(TerminalOp),
    /// Record that an agent turn started or ended; an agent's own hook calls this
    #[command(subcommand, hide = true)]
    Turn(TurnOp),
    /// The thread's folder, program, branch, base branch and last commits, read from git without fetching
    Details {
        #[arg(env = "KG_THREAD_ID")]
        id: ThreadId,
    },
    /// http and https links printed in the thread's terminals: the program's, then each extra one. A link printed again moves to the end
    Links {
        #[arg(env = "KG_THREAD_ID")]
        id: ThreadId,
    },
    /// Choose one of the agent's modes or options, as the thread lists them
    Option {
        #[arg(env = "KG_THREAD_ID")]
        id: ThreadId,
        /// The option to set, such as `mode` or `model`
        option: String,
        /// One of the values the agent offers for it
        value: String,
    },
    /// Archive a thread (`--self` for the thread that runs it)
    Archive {
        /// The thread. Required unless `--self` is given
        #[arg(env = "KG_THREAD_ID")]
        id: ThreadId,
    },
    /// Bring back an archived thread
    Unarchive {
        #[arg(env = "KG_THREAD_ID")]
        id: ThreadId,
    },
    /// Delete a thread and its history for good (`--self` for the thread that runs it)
    Delete {
        /// The thread. Required unless `--self` is given
        #[arg(env = "KG_THREAD_ID")]
        id: ThreadId,
        /// The thread where a person approves this delete
        #[arg(long, env = "KG_THREAD_ID")]
        #[serde(default)]
        approval_thread_id: Option<ThreadId>,
    },
    /// Delete each archived thread and its history for good
    DeleteArchived,
    /// Delete the archived threads it names, and their history for good
    DeleteArchivedMany {
        /// The archived threads to delete, with the archived dependents of each
        #[arg(long, value_name = "THREAD_ID")]
        ids: Vec<ThreadId>,
    },
    /// Pin or unpin a thread
    SetPinned {
        #[arg(env = "KG_THREAD_ID")]
        id: ThreadId,
        #[arg(action = clap::ArgAction::Set)]
        pinned: bool,
    },
    /// When this thread posts a system notification: default follows the global level, all, asks (only when it asks you), or muted
    Notify {
        #[arg(env = "KG_THREAD_ID")]
        id: ThreadId,
        level: ThreadNotify,
    },
    /// Rename a thread
    Rename {
        #[arg(env = "KG_THREAD_ID")]
        id: ThreadId,
        title: String,
    },
    /// Move a thread to another project; its history and children stay, and a thread out of Personal takes that project's folder
    Move {
        #[arg(env = "KG_THREAD_ID")]
        id: ThreadId,
        #[arg(long, env = "KG_PROJECT_ID")]
        project_id: ProjectId,
    },
    #[command(
        name = "parent",
        about = "Attach a thread under another thread, or detach it with `--clear`"
    )]
    SetParent {
        #[arg(env = "KG_THREAD_ID")]
        id: ThreadId,
        #[arg(help = "The parent thread to attach under")]
        parent_thread_id: Option<ThreadId>,
    },
    /// Mark a thread read
    MarkRead {
        #[arg(env = "KG_THREAD_ID")]
        id: ThreadId,
    },
    /// A plugin's metadata on a thread
    Metadata {
        #[arg(env = "KG_THREAD_ID")]
        id: ThreadId,
        #[arg(long)]
        plugin_id: PluginId,
    },
    /// Set a plugin's metadata on a thread
    SetMetadata {
        #[arg(env = "KG_THREAD_ID")]
        id: ThreadId,
        /// The plugin whose metadata this is
        #[arg(long, value_name = "PLUGIN_ID")]
        plugin_id: PluginId,
        /// The metadata as JSON
        #[arg(long, value_name = "JSON", value_parser = StringValueParser::new().map(json))]
        value: Value,
    },
    /// A thread's events
    Events {
        #[arg(env = "KG_THREAD_ID")]
        id: ThreadId,
        /// Read only events after this seq
        #[arg(long)]
        after_seq: Option<u64>,
        /// Read only events before this seq; with `--order desc`, the page above it
        #[arg(long)]
        before_seq: Option<u64>,
        /// How many events to read: 200 by default, 1000 at most
        #[arg(long)]
        limit: Option<u32>,
        #[arg(long, value_enum)]
        order: Option<Order>,
        /// Only this event type, such as `message` or `turn.ended`
        #[arg(long)]
        kind: Option<String>,
        /// Read the whole log instead of one page
        #[arg(long)]
        all: bool,
    },
    /// Wait for an event
    WaitEvent {
        #[arg(env = "KG_THREAD_ID")]
        id: ThreadId,
        #[arg(long)]
        kind: String,
        #[arg(long)]
        after_seq: Option<u64>,
        #[arg(long)]
        timeout_ms: u64,
    },
    /// Wait until a reply ends, the program ends, or the time is up
    Wait {
        #[arg(env = "KG_THREAD_ID")]
        id: ThreadId,
        /// How long to wait, in milliseconds
        #[arg(long)]
        timeout_ms: u64,
    },
    /// Ask the person a question and wait for their answer. The answer is the chosen option's text, or the text typed under Other; a cancelled question answers `cancel`
    Ask {
        #[arg(env = "KG_THREAD_ID")]
        id: ThreadId,
        title: String,
        /// An option, as id=label. Repeat for at least two
        #[arg(long = "option", value_name = "ID=LABEL", value_parser = parse_option)]
        options: Vec<InteractionOption>,
        /// One line under an option, as id=text. Repeat for any option
        #[arg(long = "describe", value_name = "ID=TEXT", value_parser = parse_detail)]
        describe: Vec<(String, String)>,
        /// Offer an Other row that answers with the text the person types
        #[arg(long)]
        other: bool,
        /// Host-drawn form fields (JSON). Omitted or empty still marks a plugin ask for a popup.
        #[arg(skip)]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fields: Option<Vec<AskField>>,
    },
    /// Run a stopped or recovered thread's program again, in its folder. Opening kagan does this for a thread that was still running.
    ///
    /// A claude thread, and a plain codex thread, resume their conversation;
    /// when kagan cannot find it, the agent starts a new one and the thread says so.
    StartAgain {
        #[arg(env = "KG_THREAD_ID")]
        id: ThreadId,
    },
    /// Agent tools offered to the thread, with plugin instructions
    Tools {
        #[arg(env = "KG_THREAD_ID")]
        id: ThreadId,
    },
    /// The thread folder's files, as paths relative to it: tracked, and untracked unless ignored
    Files {
        #[arg(env = "KG_THREAD_ID")]
        id: ThreadId,
    },
    /// Call an agent tool as the thread
    CallTool {
        #[arg(env = "KG_THREAD_ID")]
        id: ThreadId,
        name: String,
        #[arg(long, value_parser = StringValueParser::new().map(json), default_value = "{}")]
        input: Value,
    },
    /// Pending interactions waiting for an answer
    Interactions {
        #[arg(env = "KG_THREAD_ID")]
        id: ThreadId,
    },
    /// Threads whose title or kept terminal lines hold the text, ignoring case. Hidden threads are left out
    Search {
        text: String,
        /// Most threads to return, from 1 to 200; 50 when left out
        #[arg(long)]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<u32>,
        /// Also search archived threads. Each result says whether it is archived
        #[arg(long)]
        #[serde(default)]
        archived: bool,
    },
}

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

fn parse_option(raw: &str) -> Result<InteractionOption, &'static str> {
    let (id, label) = split_kv(raw, false, "an option is id=label")?;
    Ok(InteractionOption {
        id,
        label,
        description: None,
        role: None,
    })
}

fn parse_detail(raw: &str) -> Result<(String, String), &'static str> {
    split_kv(raw, false, "a description is id=text")
}

pub(super) fn parse_choice(raw: &str) -> Result<OptionChoice, &'static str> {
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
