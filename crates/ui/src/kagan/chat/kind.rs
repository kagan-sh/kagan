use std::path::Path;
use std::time::Duration;

use gpui_kit::assets::IconName;
use kg_domain::{Timestamp, ToolCall, ToolKind, ToolStatus, WorkKind};

use crate::kagan::chat::part::{ToolRow, ToolStage};

pub(super) fn icon(kind: &WorkKind) -> IconName {
    match kind {
        WorkKind::Read => IconName::FileText,
        WorkKind::Search => IconName::Search,
        WorkKind::Execute => IconName::Terminal,
        WorkKind::Edit => IconName::Pencil,
        WorkKind::Delete => IconName::Trash,
        WorkKind::Move => IconName::Move,
        WorkKind::Fetch => IconName::Globe,
        WorkKind::Think => IconName::Brain,
        WorkKind::Mcp { .. } => IconName::Puzzle,
        WorkKind::Skill { .. } => IconName::BookOpen,
        WorkKind::Other => IconName::Wrench,
    }
}

// What a call reads as when the agent gives no name kagan knows, and how much of a name a row
// shows: a row is one line, and a name is the one part an agent can make as long as it likes.
const A_TOOL: &str = "a tool";
const NAME: usize = 28;
const BADGE: usize = 14;

pub(crate) fn label(kind: &WorkKind, call: &ToolCall, stage: ToolStage) -> String {
    let word = match kind {
        WorkKind::Read => tell(stage, "Waiting to read file", "Reading file", "Read file"),
        WorkKind::Search => tell(
            stage,
            "Waiting to search files",
            "Searching files",
            "Searched files",
        ),
        WorkKind::Execute => tell(
            stage,
            "Waiting to run command",
            "Running command",
            "Ran command",
        ),
        WorkKind::Edit => tell(stage, "Waiting to edit file", "Editing file", "Edited file"),
        WorkKind::Delete => tell(
            stage,
            "Waiting to delete file",
            "Deleting file",
            "Deleted file",
        ),
        WorkKind::Move => tell(stage, "Waiting to move file", "Moving file", "Moved file"),
        WorkKind::Fetch => tell(
            stage,
            "Waiting to fetch page",
            "Fetching page",
            "Fetched page",
        ),
        WorkKind::Think => tell(stage, "Waiting to think", "Thinking", "Thought"),
        WorkKind::Mcp { server, tool } => {
            let named = cut(&format!("{server}.{tool}"), NAME);
            return match stage {
                ToolStage::Waiting => format!("Waiting to call {named}"),
                ToolStage::Running => format!("Calling {named}"),
                ToolStage::Settled => format!("Called {named}"),
            };
        }
        WorkKind::Skill { .. } => tell(
            stage,
            "Waiting to load skill",
            "Loading skill",
            "Loaded skill",
        ),
        // A call kagan did not recognise still names its tool: the agent's own word for it is
        // better than `a tool`, and the row's title says what it did.
        WorkKind::Other => {
            let name = cut(call.name.as_deref().unwrap_or(A_TOOL), NAME);
            return match stage {
                ToolStage::Waiting => format!("Waiting to use {name}"),
                ToolStage::Running => format!("Using {name}"),
                ToolStage::Settled => format!("Used {name}"),
            };
        }
    };
    word.to_owned()
}

// The whole name a row's label may have cut, so the tooltip can still say it.
pub(super) fn name(kind: &WorkKind, call: &ToolCall) -> Option<String> {
    match kind {
        WorkKind::Mcp { server, tool } => Some(format!("{server}.{tool}")),
        WorkKind::Other => call.name.clone(),
        _ => None,
    }
}

pub(super) fn badge(kind: &WorkKind) -> Option<String> {
    // The badge is a chip on one line: a server's whole name would widen the row past its edge.
    match kind {
        WorkKind::Mcp { server, .. } => Some(cut(server, BADGE)),
        WorkKind::Skill { .. } => Some("skill".into()),
        _ => None,
    }
}

pub(super) fn mono_title(kind: &WorkKind) -> bool {
    match kind {
        WorkKind::Read
        | WorkKind::Search
        | WorkKind::Execute
        | WorkKind::Edit
        | WorkKind::Delete
        | WorkKind::Move
        | WorkKind::Fetch
        | WorkKind::Mcp { .. } => true,
        WorkKind::Think | WorkKind::Skill { .. } | WorkKind::Other => false,
    }
}

fn probe<'a>(call: &'a ToolCall, keys: &[&str]) -> Option<&'a str> {
    keys.iter()
        .find_map(|key| call.input.as_ref()?.get(*key)?.as_str())
}

// The command a call runs, whole: a row's title folds it to one line, so the body draws it too.
pub(super) fn command(call: &ToolCall) -> Option<&str> {
    probe(call, &["command", "cmd"])
}

// A path from the thread's folder up, so an edit names the file rather than the temp folder it
// sits in. A path outside the folder stays whole; the row's tooltip keeps the whole one either way.
pub(super) fn from_folder(path: &str, folder: Option<&Path>) -> String {
    folder
        .and_then(|folder| Path::new(path).strip_prefix(folder).ok())
        .map_or_else(|| path.to_owned(), |rest| rest.display().to_string())
}

pub(super) fn title(kind: &WorkKind, call: &ToolCall, folder: Option<&Path>) -> Option<String> {
    let named = match kind {
        WorkKind::Read => probe(call, &["file_path", "path"]).map(str::to_owned),
        WorkKind::Search => probe(call, &["pattern", "query", "glob"]).map(str::to_owned),
        WorkKind::Execute => command(call).map(str::to_owned),
        WorkKind::Edit | WorkKind::Delete | WorkKind::Move => probe(call, &["file_path", "path"])
            .map(|path| from_folder(path, folder))
            .or_else(|| {
                call.diff
                    .first()
                    .map(|diff| from_folder(&diff.path, folder))
            }),
        WorkKind::Fetch => probe(call, &["url"]).map(str::to_owned),
        WorkKind::Skill { name } => Some(name.clone()),
        WorkKind::Mcp { .. } | WorkKind::Think | WorkKind::Other => None,
    };
    // A title the label already says is a repeat: `Used execute  execute` reads as a stutter.
    named
        .or_else(|| call.title.clone())
        .filter(|title| Some(title.as_str()) != call.name.as_deref())
        .map(|title| one_line(&title))
}

// The verb a row would lead with in the infinitive, which is the word an agent's own title uses.
fn action(kind: &WorkKind) -> Option<&'static str> {
    match kind {
        WorkKind::Read => Some("Read"),
        WorkKind::Search => Some("Search"),
        WorkKind::Execute => Some("Run"),
        WorkKind::Edit => Some("Edit"),
        WorkKind::Delete => Some("Delete"),
        WorkKind::Move => Some("Move"),
        WorkKind::Fetch => Some("Fetch"),
        WorkKind::Think => Some("Think"),
        WorkKind::Skill { .. } => Some("Load"),
        WorkKind::Mcp { .. } | WorkKind::Other => None,
    }
}

// A title that opens with the row's own verb says what the row says: the row draws it alone.
pub(super) fn leads_with_verb(title: &str, kind: &WorkKind) -> bool {
    let Some(action) = action(kind) else {
        return false;
    };
    title
        .split_whitespace()
        .next()
        .is_some_and(|word| word.eq_ignore_ascii_case(action))
}

// A row's title is one line. A command may carry a heredoc, and a newline in the title would draw
// its lines over the rows around it.
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(super) fn meta(kind: &WorkKind, tool: &ToolRow, now: Option<Timestamp>) -> Option<String> {
    let span = tool.span(now).map(span_text);
    let outcome = match kind {
        WorkKind::Read => tool
            .lines
            .map(|lines| format!("{lines} {}", plural(lines, "line", "lines"))),
        WorkKind::Execute => tool.call.output.as_deref().and_then(exit_word),
        WorkKind::Edit | WorkKind::Delete | WorkKind::Move => {
            let (more, less) = tool.counts;
            (more > 0 || less > 0).then(|| format!("+{more} −{less}"))
        }
        WorkKind::Mcp { .. }
        | WorkKind::Skill { .. }
        | WorkKind::Search
        | WorkKind::Fetch
        | WorkKind::Think
        | WorkKind::Other => None,
    };
    match (span, outcome) {
        (Some(span), Some(outcome)) => Some(format!("{span} · {outcome}")),
        (span, outcome) => outcome.or(span),
    }
}

// The lines a read's output holds, as the read row's right-hand slot counts them. Only a read's
// row says them, so no other call pays to count.
pub(super) fn lines(call: &ToolCall) -> Option<usize> {
    if call.kind != Some(ToolKind::Read) {
        return None;
    }
    call.output
        .as_deref()
        .map(|output| unfenced(output).lines().count())
}

pub(super) fn has_body(kind: &WorkKind, tool: &ToolRow) -> bool {
    match kind {
        WorkKind::Edit | WorkKind::Delete | WorkKind::Move => !tool.call.diff.is_empty(),
        _ => tool.call.input.is_some() || tool.call.output.is_some(),
    }
}

pub(super) fn of(call: &ToolCall) -> WorkKind {
    WorkKind::of(
        call.name.as_deref(),
        call.title.as_deref(),
        call.kind,
        call.input.as_ref(),
    )
}

pub(super) fn title_of(tool: &ToolRow, folder: Option<&Path>) -> Option<String> {
    title(&of(&tool.call), &tool.call, folder)
}

// The word and the name a compact chat card shows for the work in progress.
pub(crate) fn step(call: &ToolCall, folder: Option<&Path>) -> (String, Option<String>) {
    let kind = of(call);
    (
        label(&kind, call, stage_of(call.status)),
        title(&kind, call, folder),
    )
}

pub(crate) fn stage_of(status: Option<ToolStatus>) -> ToolStage {
    match status {
        Some(ToolStatus::Pending) => ToolStage::Waiting,
        Some(ToolStatus::InProgress) => ToolStage::Running,
        _ => ToolStage::Settled,
    }
}

pub(super) fn pick(done: bool, done_word: &'static str, now_word: &'static str) -> &'static str {
    if done { done_word } else { now_word }
}

pub(super) fn tell(
    stage: ToolStage,
    waiting: &'static str,
    now_word: &'static str,
    done_word: &'static str,
) -> &'static str {
    match stage {
        ToolStage::Waiting => waiting,
        ToolStage::Running => now_word,
        ToolStage::Settled => done_word,
    }
}

// An agent may wrap a command's output in a markdown fence. A block is already mono, so its fence
// lines are noise; only a first line that opens one and a last line that closes it go.
pub(super) fn unfenced(output: &str) -> &str {
    let text = output.trim();
    let Some(first) = text.lines().next() else {
        return text;
    };
    if !first.trim_start().starts_with("```") {
        return text;
    }
    let body = text[first.len()..].trim_start_matches(['\r', '\n']);
    if body.trim() == "```" {
        return "";
    }
    match body.rsplit_once('\n') {
        Some((rest, last)) if last.trim() == "```" => rest,
        _ => body,
    }
}

pub(crate) fn cut(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut end = 0;
    for (index, character) in text.char_indices() {
        if index > max {
            break;
        }
        if character.is_whitespace() {
            end = index;
        }
    }
    if end == 0 {
        return format!(
            "{}…",
            text.chars().take(max.saturating_sub(1)).collect::<String>()
        );
    }
    format!("{}…", text[..end].trim_end())
}

pub(super) fn span_text(span: Duration) -> String {
    let secs = span.as_secs().max(1);
    if secs >= 60 {
        format!("{} min {} s", secs / 60, secs % 60)
    } else {
        format!("{secs} s")
    }
}

fn exit_word(output: &str) -> Option<String> {
    let line = unfenced(output)
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())?;
    let mut words = line.split_whitespace().peekable();
    while let Some(word) = words.next() {
        let names_code = word.eq_ignore_ascii_case("exit") || word.eq_ignore_ascii_case("code");
        if !names_code {
            continue;
        }
        // `exit code 0` names the code twice, so the next word must parse as the number.
        let code = words.peek().and_then(|word| {
            word.trim_matches(|c: char| !c.is_ascii_digit())
                .parse::<u32>()
                .ok()
        });
        if let Some(code) = code {
            return Some(format!("exit {code}"));
        }
    }
    None
}

pub(super) fn plural(count: usize, one: &'static str, many: &'static str) -> &'static str {
    if count == 1 { one } else { many }
}

pub(super) fn span_of(from: Timestamp, to: Timestamp) -> Duration {
    Duration::from_millis(u64::try_from(to.0.saturating_sub(from.0).max(0)).unwrap_or(0))
}

#[cfg(test)]
#[path = "kind_test.rs"]
mod tests;
