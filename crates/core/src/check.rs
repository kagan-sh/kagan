use crate::automation::{link_valid, time_flags};
use kg_domain::{
    ATTACHMENT_LIMIT, ATTACHMENT_MAX_BYTES, Attachment, AutomationOp, BrowserOp, DiffOp,
    EVENTS_PAGE_MAX, EnvOp, EnvironmentOp, InstructionsOp, Link, Op, PageAction, PluginOp,
    PreviewOp, ProgramOp, ProjectOp, SEARCH_LIMIT, SEARCH_TEXT_MAX, SavedPromptOp, SectionOp,
    SurfaceOp, TERMINAL_COLS, TERMINAL_ROWS, TEXT_MAX, TITLE_MAX, TerminalOp, ThreadId, ThreadOp,
    Timestamp, TurnOp, UiOp, WindowOp, saved_name, split_program, unsafe_char,
};

/// Rejects an op a client must not send.
///
/// # Errors
///
/// Returns an error when a thread id is not a plain identifier (at most 128 ASCII letters,
/// digits, `_`, or `-`), when a surface id is empty or holds a control character, when a search
/// is longer than [`SEARCH_TEXT_MAX`] or names a limit outside [`SEARCH_LIMIT`], when an events
/// read names a limit over [`EVENTS_PAGE_MAX`] and not `all` (or both), when a
/// resize is outside [`TERMINAL_COLS`] and [`TERMINAL_ROWS`], when input or a report is longer
/// than [`TEXT_MAX`], when a steer or an edit of a queued message holds no text or a text over
/// [`TEXT_MAX`], when a run names one of the agent's options twice, when a prompt carries more
/// than [`ATTACHMENT_LIMIT`] files or one over [`ATTACHMENT_MAX_BYTES`], or when a window index
/// is outside 1 to 9.
pub fn check(op: &Op) -> Result<(), CheckError> {
    validate(op).map_err(CheckError)
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct CheckError(String);

impl From<String> for CheckError {
    fn from(message: String) -> Self {
        Self(message)
    }
}

impl From<&str> for CheckError {
    fn from(message: &str) -> Self {
        Self(message.to_owned())
    }
}

fn program(op: &ProgramOp) -> Result<(), String> {
    match op {
        ProgramOp::Save { name, line, .. } => {
            saved_name(name).map_err(|error| error.to_string())?;
            split_program(line)
                .map(|_| ())
                .map_err(|error| error.to_string())
        }
        ProgramOp::Rename { name, to } => {
            saved_name(name).map_err(|error| error.to_string())?;
            saved_name(to)
                .map(|_| ())
                .map_err(|error| error.to_string())
        }
        ProgramOp::Remove { name } | ProgramOp::Pin { name, .. } => saved_name(name)
            .map(|_| ())
            .map_err(|error| error.to_string()),
        _ => Ok(()),
    }
}

fn validate(op: &Op) -> Result<(), String> {
    match op {
        Op::Window(WindowOp::Thread { index }) if !(1..=9).contains(index) => {
            Err("thread index must be between 1 and 9".into())
        }
        Op::Status { thread_id, .. } => plain_opt(thread_id.as_ref()),
        Op::Thread(op) => thread_ids(op)
            .into_iter()
            .try_for_each(plain)
            .and_then(|()| terminal_size(op))
            .and_then(|()| search(op))
            .and_then(|()| queue(op))
            .and_then(|()| run_options(op))
            .and_then(|()| attachments(op))
            .and_then(|()| fork(op))
            .and_then(|()| match op {
                ThreadOp::Option { option, value, .. }
                    if option.trim().is_empty() || value.trim().is_empty() =>
                {
                    Err("an option needs a name and a value".into())
                }
                ThreadOp::Events { limit, all, .. } => events_page(*limit, *all),
                ThreadOp::Paste { text, file, .. } => carried_text(text.as_ref(), file.as_ref()),
                ThreadOp::Send { text, file, .. } => carried_text(text.as_ref(), file.as_ref()),
                ThreadOp::SendIfIdle { text, .. } if text.len() > TEXT_MAX => Err(over_cap()),
                ThreadOp::Input { text, .. } if text.len() > TEXT_MAX => Err(over_cap()),
                ThreadOp::Report { bytes, .. } if bytes.len() > TEXT_MAX => Err(over_cap()),
                _ => Ok(()),
            }),
        Op::Environment(op) => environment_thread(op),
        Op::Env(op) => env_check(op),
        Op::Project(ProjectOp::SetProgram {
            program: Some(program),
            ..
        }) => split_program(program)
            .map(|_| ())
            .map_err(|error| error.to_string()),
        Op::Program(op) => program(op),
        Op::Plugin(op) => plain_opt(plugin_thread(op)),
        Op::Browser(op) => plain(op.thread()).and_then(|()| browser_check(op)),
        Op::Ui(op) => ui_check(op),
        Op::Instructions(op) => instructions(op),
        Op::Guide { .. }
        | Op::Skill(_)
        | Op::Open
        | Op::Project(_)
        | Op::Theme(_)
        | Op::Keymap(_)
        | Op::Preference(_)
        | Op::Settings(_)
        | Op::Window(_)
        | Op::Sidebar
        | Op::Notify(_)
        | Op::Diagnostics(_)
        | Op::Update(_) => Ok(()),
        Op::Surface(op) => match op.act() {
            Some(act) => printable(act.id)
                .ok_or_else(|| "surface id must be a plain name".into())
                .and_then(|()| act.action.as_ref().map_or(Ok(()), check_page_action)),
            None => match op {
                SurfaceOp::Open { id, .. } | SurfaceOp::Close { id, .. } => {
                    printable(id).ok_or_else(|| "surface id must be a plain name".into())
                }
                _ => Ok(()),
            },
        },
        Op::Automation(op) => valid(op),
        Op::Section(op) => match op {
            SectionOp::Create { name, thread_id } => {
                section_name(name).and_then(|()| plain_opt(thread_id.as_ref()))
            }
            SectionOp::File { thread_id, .. } => plain(thread_id),
            SectionOp::Rename { name, .. } => section_name(name),
            SectionOp::Delete { .. } => Ok(()),
        },
        Op::SavedPrompt(op) => saved_prompt(op),
        Op::Diff(op) => diff_check(op),
        Op::Preview(op) => match op {
            PreviewOp::Show { thread_id, path } | PreviewOp::Image { thread_id, path } => {
                plain_opt(thread_id.as_ref()).and_then(|()| {
                    printable(path).ok_or_else(|| "preview path must be a plain path".into())
                })
            }
        },
    }
}

fn instructions(op: &InstructionsOp) -> Result<(), String> {
    match op {
        InstructionsOp::Set {
            text: Some(text), ..
        } if text
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t')) =>
        {
            Err("the rules cannot hold a control character other than a line break or tab".into())
        }
        _ => Ok(()),
    }
}

fn section_name(name: &str) -> Result<(), String> {
    if name.chars().any(unsafe_char) {
        Err("a section name cannot hold a control or bidi character".into())
    } else {
        Ok(())
    }
}

fn printable(text: &str) -> Option<()> {
    (!text.is_empty() && !text.chars().any(unsafe_char)).then_some(())
}

fn terminal_size(op: &ThreadOp) -> Result<(), String> {
    match op {
        ThreadOp::Resize { cols, rows, .. }
            if !TERMINAL_COLS.contains(cols) || !TERMINAL_ROWS.contains(rows) =>
        {
            Err(format!(
                "terminal size must be {} to {} columns and {} to {} rows",
                TERMINAL_COLS.start(),
                TERMINAL_COLS.end(),
                TERMINAL_ROWS.start(),
                TERMINAL_ROWS.end()
            ))
        }
        _ => Ok(()),
    }
}

fn ui_check(op: &UiOp) -> Result<(), String> {
    match op {
        UiOp::Fill { text, .. } if text.len() > TEXT_MAX => Err(over_cap()),
        UiOp::Press { key, .. } if key.trim().is_empty() => Err("key must not be empty".into()),
        _ => Ok(()),
    }
}

fn fork(op: &ThreadOp) -> Result<(), String> {
    match op {
        ThreadOp::EditSent { text, .. } if text.len() > TEXT_MAX => Err(over_cap()),
        ThreadOp::Continue {
            title: Some(title), ..
        } => thread_title(title),
        _ => Ok(()),
    }
}

fn thread_title(title: &str) -> Result<(), String> {
    let title: String = title
        .chars()
        .filter(|ch| !kg_domain::unsafe_char(*ch))
        .collect();
    let title = title.trim();
    if title.is_empty() {
        Err("a thread needs a title".into())
    } else if title.chars().count() > TITLE_MAX {
        Err(format!(
            "a thread title is longer than {TITLE_MAX} characters"
        ))
    } else {
        Ok(())
    }
}

fn events_page(limit: Option<u32>, all: bool) -> Result<(), String> {
    match (limit, all) {
        (Some(_), true) => Err("a read takes --all or --limit, not both".into()),
        (Some(limit), false) if limit > EVENTS_PAGE_MAX => Err(format!(
            "at most {EVENTS_PAGE_MAX} events a read; use --all for the whole log"
        )),
        _ => Ok(()),
    }
}

fn queue(op: &ThreadOp) -> Result<(), String> {
    match op {
        ThreadOp::Steer {
            text: Some(text),
            message: None,
            ..
        } => queued_text(text, op),
        ThreadOp::Steer {
            text: Some(_),
            message: Some(_),
            ..
        } => Err("pass the text or --message, not both".into()),
        ThreadOp::Steer {
            text: None,
            message: None,
            ..
        } => Err("pass the text or a --message to steer".into()),
        ThreadOp::Steer {
            text: None,
            message: Some(_),
            attachments,
            ..
        } if !attachments.is_empty() => {
            Err("files ride new text, not a waiting message, which keeps its own".into())
        }
        ThreadOp::EditQueued { text, .. } if text.len() > TEXT_MAX => Err(over_cap()),
        _ => Ok(()),
    }
}

fn queued_text(text: &str, op: &ThreadOp) -> Result<(), String> {
    if text.trim().is_empty() && !carries_files(op) {
        Err("a queued message needs text".into())
    } else if text.len() > TEXT_MAX {
        Err(over_cap())
    } else {
        Ok(())
    }
}

fn carries_files(op: &ThreadOp) -> bool {
    match op {
        ThreadOp::Input { attachments, .. } | ThreadOp::Steer { attachments, .. } => {
            !attachments.is_empty()
        }
        _ => false,
    }
}

fn attachments(op: &ThreadOp) -> Result<(), String> {
    let Some(files) = files_of(op) else {
        return Ok(());
    };
    let files: Vec<&Attachment> = files
        .iter()
        .filter(|file| !matches!(file, Attachment::Mention { .. }))
        .collect();
    if files.len() > ATTACHMENT_LIMIT {
        return Err(format!(
            "a message carries at most {ATTACHMENT_LIMIT} files"
        ));
    }
    for file in files {
        let (name, size) = match file {
            Attachment::Image {
                name,
                data,
                uri,
                size,
                ..
            } => {
                if data.is_empty() && uri.as_deref().is_none_or(|path| path.trim().is_empty()) {
                    return Err(format!("{name} carries no image data or path"));
                }
                let bytes = if data.is_empty() {
                    *size
                } else {
                    image_bytes(data).max(*size)
                };
                (name, bytes)
            }
            Attachment::File { name, size, .. } => (name, *size),
            Attachment::Mention { .. } => continue,
        };
        if size > ATTACHMENT_MAX_BYTES {
            return Err(format!(
                "{name} is over the {} MiB limit for one file",
                ATTACHMENT_MAX_BYTES >> 20
            ));
        }
    }
    Ok(())
}

fn files_of(op: &ThreadOp) -> Option<&[Attachment]> {
    match op {
        ThreadOp::Input { attachments, .. } | ThreadOp::Steer { attachments, .. } => {
            Some(attachments)
        }
        _ => None,
    }
}

fn image_bytes(data: &str) -> u64 {
    let padding = data.bytes().rev().take_while(|byte| *byte == b'=').count() as u64;
    (data.len() as u64 / 4 * 3).saturating_sub(padding)
}

fn search(op: &ThreadOp) -> Result<(), String> {
    match op {
        ThreadOp::Search { text, .. } if text.chars().count() > SEARCH_TEXT_MAX => Err(format!(
            "search text is longer than {SEARCH_TEXT_MAX} characters"
        )),
        ThreadOp::Search {
            limit: Some(limit), ..
        } if !(1..=SEARCH_LIMIT).contains(limit) => {
            Err(format!("--limit must be from 1 to {SEARCH_LIMIT}"))
        }
        _ => Ok(()),
    }
}

fn plain(id: &ThreadId) -> Result<(), String> {
    if id.plain() {
        Ok(())
    } else {
        Err("thread id must be a plain identifier".into())
    }
}

fn plain_opt(id: Option<&ThreadId>) -> Result<(), String> {
    id.map_or(Ok(()), plain)
}

fn run_options(op: &ThreadOp) -> Result<(), String> {
    let ThreadOp::Run(run) = op else {
        return Ok(());
    };
    if !run.options.is_empty() && run.link == Link::Terminal {
        return Err(
            "options belong to a chat agent; a terminal thread sets them in its program line"
                .into(),
        );
    }
    match (&run.prompt, &run.prompt_file) {
        (Some(_), Some(_)) => return Err("pass the prompt or --prompt-file, not both".into()),
        (None, Some(_)) => return Err("send the text, not a path".into()),
        (Some(text), None) if text.trim().is_empty() => {
            return Err("a prompt needs text".into());
        }
        (Some(text), None) if text.len() > TEXT_MAX => return Err(over_cap()),
        _ => {}
    }
    if run.prompt.is_some() && run.link == Link::Terminal {
        return Err("a prompt needs a chat thread; run with --link acp".into());
    }
    let mut seen = std::collections::BTreeSet::new();
    for choice in &run.options {
        if choice.id.trim().is_empty() || choice.value.trim().is_empty() {
            return Err("an option needs a name and a value".into());
        }
        if !seen.insert(choice.id.trim()) {
            return Err(format!("--option {} is set twice", choice.id.trim()));
        }
    }
    Ok(())
}

fn thread_ids(op: &ThreadOp) -> Vec<&ThreadId> {
    match op {
        ThreadOp::List { .. } | ThreadOp::Search { .. } | ThreadOp::DeleteArchived => Vec::new(),
        ThreadOp::DeleteArchivedMany { ids } => ids.iter().collect(),
        ThreadOp::Run(run) => run
            .parent_thread_id
            .as_ref()
            .into_iter()
            .chain(run.lifecycle_owner_thread_id.as_ref())
            .collect(),
        ThreadOp::Delete {
            id,
            approval_thread_id,
        } => approval_thread_id
            .iter()
            .chain(std::iter::once(id))
            .collect(),
        ThreadOp::Get { id, .. }
        | ThreadOp::Stop { id, .. }
        | ThreadOp::Move { id, .. }
        | ThreadOp::Cancel { id }
        | ThreadOp::Option { id, .. }
        | ThreadOp::Input { id, .. }
        | ThreadOp::Resize { id, .. }
        | ThreadOp::Screen { id, .. }
        | ThreadOp::Scroll { id, .. }
        | ThreadOp::Select { id, .. }
        | ThreadOp::Copy { id, .. }
        | ThreadOp::Paste { id, .. }
        | ThreadOp::Send { id, .. }
        | ThreadOp::SendIfIdle { id, .. }
        | ThreadOp::Steer { id, .. }
        | ThreadOp::EditSent { id, .. }
        | ThreadOp::Continue { id, .. }
        | ThreadOp::Queue { id }
        | ThreadOp::EditQueued { id, .. }
        | ThreadOp::Unqueue { id, .. }
        | ThreadOp::Report { id, .. }
        | ThreadOp::Turn(TurnOp::Start { id } | TurnOp::End { id })
        | ThreadOp::Terminal(
            TerminalOp::New { id } | TerminalOp::List { id } | TerminalOp::Close { id, .. },
        )
        | ThreadOp::Details { id }
        | ThreadOp::Links { id }
        | ThreadOp::Archive { id, .. }
        | ThreadOp::Unarchive { id, .. }
        | ThreadOp::SetPinned { id, .. }
        | ThreadOp::Notify { id, .. }
        | ThreadOp::Rename { id, .. }
        | ThreadOp::MarkRead { id, .. }
        | ThreadOp::Metadata { id, .. }
        | ThreadOp::SetMetadata { id, .. }
        | ThreadOp::Events { id, .. }
        | ThreadOp::WaitEvent { id, .. }
        | ThreadOp::Wait { id, .. }
        | ThreadOp::Ask { id, .. }
        | ThreadOp::StartAgain { id, .. }
        | ThreadOp::Tools { id, .. }
        | ThreadOp::Files { id }
        | ThreadOp::CallTool { id, .. }
        | ThreadOp::Interactions { id, .. } => vec![id],
        ThreadOp::Wake { thread_id } => vec![thread_id],
        ThreadOp::SetParent {
            id,
            parent_thread_id,
        } => parent_thread_id.iter().chain(std::iter::once(id)).collect(),
    }
}

fn diff_check(op: &DiffOp) -> Result<(), String> {
    match op {
        DiffOp::List { query } | DiffOp::Show { query, .. } => plain(&query.thread_id),
        DiffOp::Commits { thread_id } | DiffOp::Annotations { thread_id, .. } => plain(thread_id),
        DiffOp::Open {
            thread_id, line, ..
        } => {
            plain(thread_id)?;
            if line.is_some_and(|line| line == 0) {
                return Err("line must be at least 1".into());
            }
            Ok(())
        }
        DiffOp::Annotate {
            thread_id,
            path,
            line,
            end,
            body,
            ..
        } => {
            plain(thread_id)?;
            if path.trim().is_empty() {
                return Err("an annotation needs a path".into());
            }
            if body.trim().is_empty() {
                return Err("an annotation needs a body".into());
            }
            if body.len() > kg_domain::ANNOTATION_BODY_MAX {
                return Err(format!(
                    "an annotation body is longer than {} bytes",
                    kg_domain::ANNOTATION_BODY_MAX
                ));
            }
            if *line == 0 {
                return Err("line must be at least 1".into());
            }
            if end.is_some_and(|end| end < *line) {
                return Err("the end line must not be before the start line".into());
            }
            Ok(())
        }
        DiffOp::Clear {
            thread_id,
            id,
            path,
            all,
        } => {
            plain(thread_id)?;
            if id.is_none() && path.is_none() && !all {
                return Err("a clear needs --id, --path or --all".into());
            }
            if id
                .iter()
                .chain(path.iter())
                .any(|value| value.trim().is_empty())
            {
                return Err("a clear target must not be empty".into());
            }
            Ok(())
        }
    }
}

fn env_check(op: &EnvOp) -> Result<(), String> {
    match op {
        EnvOp::List { .. } => Ok(()),
        EnvOp::Set {
            thread_id: Some(_), ..
        }
        | EnvOp::Remove {
            thread_id: Some(_), ..
        } => Err(
            "a thread cannot change environment variables; set them in Settings → General or on the project's page"
                .into(),
        ),
        EnvOp::Set { name, value, .. } => {
            variable_name(name)?;
            value.as_deref().map_or(Ok(()), variable_value)
        }
        EnvOp::Remove { name, .. } => shell_name(name),
    }
}

fn saved_prompt(op: &SavedPromptOp) -> Result<(), String> {
    match op {
        SavedPromptOp::Add { title, body, .. } => {
            prompt_title(title).and_then(|()| body.as_deref().map_or(Ok(()), prompt_body))
        }
        SavedPromptOp::Edit { id, title, body } => prompt_id(id)
            .and_then(|()| prompt_title(title))
            .and_then(|()| prompt_body(body)),
        SavedPromptOp::Search { text } if text.chars().count() > SEARCH_TEXT_MAX => Err(format!(
            "search text is longer than {SEARCH_TEXT_MAX} characters"
        )),
        SavedPromptOp::Search { .. } => Ok(()),
        SavedPromptOp::Star { id, .. } | SavedPromptOp::Delete { id } => prompt_id(id),
        SavedPromptOp::Send { id, thread_id } => prompt_id(id).and_then(|()| plain(thread_id)),
    }
}

fn prompt_title(title: &str) -> Result<(), String> {
    let title = title.trim();
    if title.is_empty() {
        Err("a saved prompt needs a title".into())
    } else if title.chars().count() > TITLE_MAX {
        Err(format!(
            "a saved prompt title is longer than {TITLE_MAX} characters"
        ))
    } else if title.chars().any(kg_domain::unsafe_char) {
        Err("a saved prompt title cannot hold a control or bidi character".into())
    } else {
        Ok(())
    }
}

fn prompt_body(body: &str) -> Result<(), String> {
    if body.trim().is_empty() || !body.chars().any(|c| !c.is_control()) {
        Err("a saved prompt needs text".into())
    } else if body.len() > TEXT_MAX {
        Err(over_cap())
    } else {
        Ok(())
    }
}

fn prompt_id(id: &kg_domain::SavedPromptId) -> Result<(), String> {
    if id.plain() {
        Ok(())
    } else {
        Err("saved prompt id must be a plain identifier".into())
    }
}

fn environment_thread(op: &EnvironmentOp) -> Result<(), String> {
    match op {
        EnvironmentOp::Restore { thread_id } => plain(thread_id),
        EnvironmentOp::Setup { rev, .. } if rev.starts_with('-') => {
            Err("a revision cannot start with -".into())
        }
        EnvironmentOp::Get { .. }
        | EnvironmentOp::Branches { .. }
        | EnvironmentOp::Setup { .. }
        | EnvironmentOp::SetBase { .. }
        | EnvironmentOp::Remove { .. } => Ok(()),
    }
}

fn plugin_thread(op: &PluginOp) -> Option<&ThreadId> {
    match op {
        PluginOp::Cli { thread_id, .. }
        | PluginOp::Command { thread_id, .. }
        | PluginOp::Reload { thread_id, .. }
        | PluginOp::Dev { thread_id, .. }
        | PluginOp::Install { thread_id, .. }
        | PluginOp::Update { thread_id, .. }
        | PluginOp::Config { thread_id, .. }
        | PluginOp::Remove { thread_id, .. } => thread_id.as_ref(),
        PluginOp::Start
        | PluginOp::CancelInstall
        | PluginOp::New { .. }
        | PluginOp::Check { .. }
        | PluginOp::Outdated
        | PluginOp::Share { .. }
        | PluginOp::Logs { .. }
        | PluginOp::Types { .. }
        | PluginOp::List
        | PluginOp::Enable { .. }
        | PluginOp::Disable { .. }
        | PluginOp::Rail { .. } => None,
    }
}

const NAME_MAX: usize = 120;

fn valid(op: &AutomationOp) -> Result<(), String> {
    match op {
        AutomationOp::Add {
            name,
            body,
            program,
            link,
            time,
            options,
            ..
        } => {
            name_text(name)?;
            text(body)?;
            program_line(program)?;
            link_valid(*link, program, options).map_err(|error| error.to_string())?;
            time_flags(time, Timestamp(0)).map(drop)
        }
        AutomationOp::Update {
            name,
            text: body,
            program,
            time,
            ..
        } => {
            if let Some(name) = name {
                name_text(name)?;
            }
            if let Some(body) = body {
                text(body)?;
            }
            if let Some(program) = program {
                program_line(program)?;
            }
            match time.count() {
                0 => Ok(()),
                1 => time_flags(time, Timestamp(0)).map(drop),
                _ => Err(
                    "an update takes one time: --every, --daily, --weekdays, --cron, or --in"
                        .into(),
                ),
            }
        }
        AutomationOp::Run { .. }
        | AutomationOp::Pause { .. }
        | AutomationOp::Resume { .. }
        | AutomationOp::Delete { .. }
        | AutomationOp::List { .. }
        | AutomationOp::Open { .. } => Ok(()),
    }
}

fn name_text(name: &str) -> Result<(), String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("an automation needs a name".into());
    }
    if name.chars().any(kg_domain::unsafe_char) {
        return Err("an automation name cannot hold a control or bidi character".into());
    }
    if name.chars().count() > NAME_MAX {
        return Err(format!("a name is over {NAME_MAX} characters"));
    }
    Ok(())
}

fn text(body: &str) -> Result<(), String> {
    if body.trim().is_empty() {
        return Err("an automation needs text".into());
    }
    if body.len() > TEXT_MAX {
        return Err(over_cap());
    }
    Ok(())
}

fn program_line(program: &str) -> Result<(), String> {
    kg_domain::split_program(program.trim())
        .map(|_| ())
        .map_err(|error| error.to_string())
}

const ENV_VALUE_MAX_BYTES: usize = 1024;

fn shell_name(name: &str) -> Result<(), String> {
    let mut chars = name.chars();
    let starts = matches!(chars.next(), Some(first) if first.is_ascii_alphabetic() || first == '_');
    if starts && chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_') {
        Ok(())
    } else {
        Err("a variable name is letters, digits and _, and does not start with a digit".into())
    }
}

pub(crate) fn refused_env_name(name: &str) -> Option<String> {
    let upper = name.to_ascii_uppercase();
    if upper.starts_with("KG_") || upper == "PATH" {
        return Some("kagan sets KG_* names and PATH, so those cannot be set".into());
    }
    if upper.starts_with("LD_") || upper.starts_with("DYLD_") {
        return Some(format!(
            "{name} changes what the loader runs, so kagan refuses it"
        ));
    }
    if matches!(
        upper.as_str(),
        "BASH_ENV" | "ENV" | "GIT_EXEC_PATH" | "GIT_SSH_COMMAND"
    ) {
        return Some(format!(
            "{name} runs a command before the program starts, so kagan refuses it"
        ));
    }
    None
}

fn variable_name(name: &str) -> Result<(), String> {
    shell_name(name)?;
    refused_env_name(name).map_or(Ok(()), Err)
}

fn variable_value(value: &str) -> Result<(), String> {
    if value.is_empty() {
        Err("the value is empty".into())
    } else if value.len() > ENV_VALUE_MAX_BYTES {
        Err(format!("the value is over {ENV_VALUE_MAX_BYTES} bytes"))
    } else if value.contains(['\n', '\r', '\0']) {
        Err("the value must be one line".into())
    } else {
        Ok(())
    }
}

fn carried_text<P>(text: Option<&String>, file: Option<&P>) -> Result<(), String> {
    match (text, file) {
        (Some(_), Some(_)) => Err("pass the text or --file, not both".into()),
        (None, None) => Err("pass the text or --file".into()),
        (None, Some(_)) => Err("send the text, not a path".into()),
        (Some(text), None) if text.len() > TEXT_MAX => Err(over_cap()),
        (Some(_), None) => Ok(()),
    }
}

fn over_cap() -> String {
    format!("text is over {} MiB", TEXT_MAX >> 20)
}

pub(super) fn check_page_action(action: &PageAction<'_>) -> Result<(), String> {
    match action {
        PageAction::Fill { text, .. } | PageAction::Type { text } if text.len() > TEXT_MAX => {
            Err(over_cap())
        }
        PageAction::Type { text: "" } => Err("text must not be empty".into()),
        PageAction::Press { key } if key.trim().is_empty() => Err("key must not be empty".into()),
        PageAction::Scroll { dy } if !dy.is_finite() => Err("scroll must be a number".into()),
        _ => Ok(()),
    }
}

pub(super) fn browser_check(op: &BrowserOp) -> Result<(), String> {
    match op {
        BrowserOp::Open { url, .. }
        | BrowserOp::Goto { url, .. }
        | BrowserOp::TabNew { url: Some(url), .. }
            if url.trim().is_empty() =>
        {
            Err("type a web address, such as example.com".into())
        }
        BrowserOp::Fill { text, file, .. } => carried_text(text.as_ref(), file.as_ref()),
        BrowserOp::Eval { js, .. } if js.len() > TEXT_MAX => Err(over_cap()),
        _ => op.action().as_ref().map_or(Ok(()), check_page_action),
    }
}

#[cfg(test)]
#[path = "check_env_test.rs"]
mod env_tests;
