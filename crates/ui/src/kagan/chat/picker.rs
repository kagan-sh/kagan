//! The prompt's two lists: `/` over the commands the agent advertised, and `@` over the things a
//! prompt can name — this project's threads, the projects, the folder's folders and its files.
//! Each list is the token the person is typing, filtered as they type; picking one replaces that
//! whole token, and the keyboard stays in the box.

use std::collections::BTreeSet;
use std::ops::Range;

use gpui_kit::assets::IconName;
use gpui_kit::{App, Context, Focusable as _, ScrollStrategy, UniformListScrollHandle, Window};

use super::ChatView;
use super::draft;
use crate::kagan::search::Search;

mod rows;
pub(super) use rows::card;

/// The folder's files, read once per chat.
pub(super) enum Files {
    Idle,
    Loading { _task: gpui_kit::Task<()> },
    Loaded(Vec<String>),
}

impl Files {
    fn list(&self) -> &[String] {
        match self {
            Self::Loaded(files) => files,
            _ => &[],
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Trigger {
    Command,
    File,
}

impl Trigger {
    fn of(ch: char) -> Option<Self> {
        match ch {
            '/' => Some(Self::Command),
            '@' => Some(Self::File),
            _ => None,
        }
    }

    // What a file list says about the folder it reads, under the groups: the folder may still be
    // read, or git may list nothing in it, and either way the person is told which.
    fn note(self, files: &Files) -> Option<&'static str> {
        match (self, files) {
            (Self::Command, _) => None,
            (Self::File, Files::Idle | Files::Loading { .. }) => Some("Reading files…"),
            (Self::File, Files::Loaded(files)) => {
                files.is_empty().then_some("No files git lists here.")
            }
        }
    }
}

/// What a row names, which gives its group, mark and element id.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Command,
    Thread,
    Project,
    Folder,
    File,
}

impl Kind {
    fn group(self) -> &'static str {
        match self {
            Self::Command => "Commands",
            Self::Thread => "Threads",
            Self::Project => "Projects",
            Self::Folder => "Folders",
            Self::File => "Files",
        }
    }

    fn icon(self) -> IconName {
        match self {
            Self::Command => IconName::Command,
            Self::Thread => IconName::MessagesSquare,
            Self::Project => IconName::Boxes,
            Self::Folder => IconName::Folder,
            Self::File => IconName::FileText,
        }
    }

    fn prefix(self) -> &'static str {
        match self {
            Self::Command => "command",
            Self::Thread => "thread",
            Self::Project => "project",
            Self::Folder => "folder",
            Self::File => "file",
        }
    }
}

#[derive(Clone)]
pub(super) struct Choice {
    kind: Kind,
    /// The row's own name or id, so the element id stays the same across filters.
    key: String,
    label: String,
    /// The agent's description, or the project a thread or project row belongs to.
    detail: Option<String>,
    /// The small word at the row's right end, such as `child thread`.
    badge: Option<&'static str>,
    /// What replaces the token.
    insert: String,
    /// The agent's hint for the input a command takes.
    hint: Option<String>,
}

#[derive(Clone, Copy)]
pub(super) enum Line {
    Header(&'static str),
    Row(usize),
    Note(&'static str),
}

pub(super) struct Picker {
    pub(super) trigger: Trigger,
    pub(super) search: Search<Choice>,
    pub(super) lines: Vec<Line>,
    pub(super) scroll: UniformListScrollHandle,
    /// What a file list says about its folder, under the groups.
    pub(super) note: Option<&'static str>,
}

fn keeps(choice: &Choice, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    let detail = choice
        .detail
        .as_deref()
        .is_some_and(|detail| detail.to_lowercase().contains(needle));
    match choice.kind {
        Kind::Command => fuzzy(&choice.key.to_lowercase(), needle) || detail,
        _ => choice.label.to_lowercase().contains(needle) || detail,
    }
}

// A command matches on letters in order, so `/co` finds `compact` and `context`.
fn fuzzy(name: &str, needle: &str) -> bool {
    let mut letters = name.chars();
    needle.chars().all(|want| letters.any(|have| have == want))
}

/// The token the caret is in, when it starts with `/` or `@` at a word boundary: its trigger, its
/// whole range, and the query between the trigger and the caret.
pub(super) fn token(text: &str, caret: usize) -> Option<(Trigger, Range<usize>, &str)> {
    let caret = caret.min(text.len());
    let start = text[..caret]
        .char_indices()
        .rev()
        .find(|(_, ch)| ch.is_whitespace())
        .map_or(0, |(index, ch)| index + ch.len_utf8());
    let trigger = Trigger::of(text[start..].chars().next()?)?;
    let end = text[start..]
        .char_indices()
        .find(|(_, ch)| ch.is_whitespace())
        .map_or(text.len(), |(index, _)| start + index);
    // A caret at the trigger itself is not inside the token, so there is no query to read.
    Some((trigger, start..end, text.get(start + 1..caret)?))
}

impl Picker {
    fn new(
        trigger: Trigger,
        choices: Vec<Choice>,
        query: &str,
        note: Option<&'static str>,
    ) -> Self {
        let mut search = Search::default();
        search.set_all(choices, keeps);
        search.search(query, keeps);
        let mut picker = Self {
            trigger,
            search,
            lines: Vec::new(),
            scroll: UniformListScrollHandle::default(),
            note,
        };
        picker.relist();
        picker
    }

    // The rows the query leaves, with a header wherever the group changes, so the one list draws
    // the groups in order and a group with no match keeps no header.
    fn relist(&mut self) {
        self.lines.clear();
        let mut group = None;
        for (index, choice) in self.search.matches.iter().enumerate() {
            if group != Some(choice.kind.group()) {
                group = Some(choice.kind.group());
                self.lines.push(Line::Header(choice.kind.group()));
            }
            self.lines.push(Line::Row(index));
        }
        self.lines.extend(self.note.map(Line::Note));
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
    }

    fn query(&mut self, query: &str) {
        if query != self.search.query {
            self.search.search(query, keeps);
            self.relist();
        }
    }

    fn line_of_cursor(&self) -> usize {
        self.lines
            .iter()
            .position(|line| matches!(line, Line::Row(index) if *index == self.search.cursor))
            .unwrap_or(0)
    }
}

impl ChatView {
    // Every edit of the box asks the token under the caret whether it still starts a list. A
    // dismissed token stays closed until it changes.
    pub(super) fn track_picker(&mut self, cx: &mut Context<Self>) {
        let (text, caret) = {
            let prompt = self.prompt.read(cx);
            (prompt.value().to_string(), prompt.cursor())
        };
        let Some((trigger, range, query)) = token(&text, caret) else {
            self.picker = None;
            self.dismissed = None;
            return;
        };
        if self.dismissed.as_deref() == Some(&text[range]) {
            self.picker = None;
            return;
        }
        self.dismissed = None;
        match self.picker.as_mut() {
            Some(picker) if picker.trigger == trigger => picker.query(query),
            _ => self.open_picker(trigger, query, cx),
        }
    }

    // A later command list replaces the rows of a list already open, so `/` never shows a stale
    // snapshot the agent has moved past.
    pub(super) fn refresh_commands(&mut self) {
        if self
            .picker
            .as_ref()
            .is_none_or(|picker| picker.trigger != Trigger::Command)
        {
            return;
        }
        let choices = self.command_choices();
        if let Some(picker) = self.picker.as_mut() {
            picker.search.set_all(choices, keeps);
            picker.relist();
        }
    }

    // The hint a picked command asks for, while the draft still leads with that command.
    pub(super) fn command_hint(&self, prompt: &str) -> Option<&str> {
        let (name, hint) = self.command_hint.as_ref()?;
        let command = format!("/{name}");
        let leads = prompt.trim_start().strip_prefix(&command)?;
        (leads.is_empty() || leads.starts_with(char::is_whitespace)).then_some(hint)
    }

    fn open_picker(&mut self, trigger: Trigger, query: &str, cx: &mut Context<Self>) {
        let choices = match trigger {
            Trigger::Command => self.command_choices(),
            Trigger::File => self.mention_choices(cx),
        };
        let note = trigger.note(&self.files);
        self.picker = Some(Picker::new(trigger, choices, query, note));
        if trigger == Trigger::File && matches!(self.files, Files::Idle) {
            self.load_files(cx);
        }
        cx.notify();
    }

    fn command_choices(&self) -> Vec<Choice> {
        self.transcript
            .commands
            .iter()
            .map(|command| Choice {
                kind: Kind::Command,
                key: command.name.clone(),
                label: format!("/{}", command.name),
                detail: (!command.description.is_empty()).then(|| command.description.clone()),
                badge: None,
                insert: format!("/{}", command.name),
                hint: command.hint.clone(),
            })
            .collect()
    }

    // The things `@` offers, in the order the list groups them: this project's threads with the
    // child threads first, every project, the folders the files sit in, then the files.
    fn mention_choices(&self, cx: &App) -> Vec<Choice> {
        let workspace = kg_core::Workspace::global(cx);
        let workspace = workspace.read(cx);
        let sidebar = workspace.sidebar(cx);
        let project_id = workspace
            .thread(&self.thread)
            .map(|thread| thread.read(cx).record().project_id.clone());
        let mut choices = Vec::new();
        let mut threads: Vec<&kg_domain::Thread> = sidebar
            .threads
            .iter()
            .filter(|thread| {
                Some(&thread.project_id) == project_id.as_ref() && thread.id != self.thread
            })
            .collect();
        threads.sort_by_key(|thread| thread.parent_thread_id.is_none());
        for thread in threads {
            let project = sidebar
                .projects
                .iter()
                .find(|project| project.id == thread.project_id)
                .map(|project| project.name.clone());
            choices.push(Choice {
                kind: Kind::Thread,
                key: thread.id.0.clone(),
                label: thread.title.clone(),
                detail: project,
                badge: thread.parent_thread_id.is_some().then_some("child thread"),
                insert: format!("@thread:{}", thread.id.0),
                hint: None,
            });
        }
        for project in &sidebar.projects {
            choices.push(Choice {
                kind: Kind::Project,
                key: project.id.0.clone(),
                label: project.name.clone(),
                detail: None,
                badge: None,
                insert: format!("@project:{}", project.id.0),
                hint: None,
            });
        }
        let files = self.files.list();
        let mut folders = BTreeSet::new();
        for path in files {
            let mut rest = path.as_str();
            while let Some((folder, _)) = rest.rsplit_once('/') {
                folders.insert(format!("{folder}/"));
                rest = folder;
            }
        }
        for folder in folders {
            choices.push(Choice {
                kind: Kind::Folder,
                key: folder.clone(),
                label: folder.clone(),
                detail: None,
                badge: None,
                insert: mention(&folder),
                hint: None,
            });
        }
        for path in files {
            choices.push(Choice {
                kind: Kind::File,
                key: path.clone(),
                label: path.clone(),
                detail: None,
                badge: None,
                insert: mention(path),
                hint: None,
            });
        }
        choices
    }

    // The folder's files arrive on the background executor; a list already open over them takes
    // them, and keeps the query it was given.
    fn load_files(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.files, Files::Idle) {
            return;
        }
        let op = kg_domain::Op::Thread(kg_domain::ThreadOp::Files {
            id: self.thread.clone(),
        });
        let read = kg_core::Workspace::dispatch(op, cx);
        self.files = Files::Loading {
            _task: cx.spawn(async move |this, cx| {
                let files: Vec<String> = match read.await {
                    Ok(kg_domain::OpResult::Files(files)) => files
                        .into_iter()
                        .map(|path| path.to_string_lossy().into_owned())
                        .collect(),
                    _ => Vec::new(),
                };
                _ = this.update(cx, |this, cx| {
                    this.files = Files::Loaded(files);
                    let choices = this.mention_choices(cx);
                    let note = Trigger::File.note(&this.files);
                    if let Some(picker) = this
                        .picker
                        .as_mut()
                        .filter(|picker| picker.trigger == Trigger::File)
                    {
                        picker.note = note;
                        picker.search.set_all(choices, keeps);
                        picker.relist();
                    }
                    cx.notify();
                });
            }),
        };
    }

    pub(super) fn close_picker(&mut self, cx: &mut Context<Self>) {
        if self.picker.take().is_none() {
            return;
        }
        let text = self.prompt.read(cx).value().to_string();
        let caret = self.prompt.read(cx).cursor();
        if let Some((_, range, _)) = token(&text, caret) {
            // Escape keeps the list closed until the token changes.
            self.dismissed = Some(text[range].to_owned());
        }
        cx.notify();
    }

    // One key from the box while a list is open: it moves, picks, or closes, and never reaches the
    // text area or the window's own Escape. A key the list cannot use goes on to the box.
    pub(super) fn picker_key(
        &mut self,
        keystroke: &gpui_kit::Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let open = self
            .picker
            .as_ref()
            .is_some_and(|_| self.prompt.read(cx).focus_handle(cx).is_focused(window));
        if !open {
            return false;
        }
        match keystroke.key.as_str() {
            "up" | "down" => {
                let step = if keystroke.key == "up" { -1 } else { 1 };
                if let Some(picker) = self.picker.as_mut() {
                    picker.search.move_by(step);
                    picker
                        .scroll
                        .scroll_to_item(picker.line_of_cursor(), ScrollStrategy::Nearest);
                }
                cx.notify();
            }
            "enter" | "tab" => {
                if self
                    .picker
                    .as_ref()
                    .is_some_and(|picker| picker.search.selected().is_none())
                {
                    // Nothing to pick: Enter belongs to the box, which sends the words.
                    self.close_picker(cx);
                    return false;
                }
                self.pick_picker(window, cx);
            }
            "escape" => self.close_picker(cx),
            _ => return false,
        }
        true
    }

    pub(super) fn pick_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(choice) = self
            .picker
            .as_ref()
            .and_then(|picker| picker.search.selected().cloned())
        else {
            return;
        };
        self.insert_choice(choice, window, cx);
    }

    pub(super) fn pick_index(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(picker) = self.picker.as_mut() {
            picker.search.cursor = index;
        }
        self.pick_picker(window, cx);
    }

    fn insert_choice(&mut self, choice: Choice, window: &mut Window, cx: &mut Context<Self>) {
        self.picker = None;
        let text = self.prompt.read(cx).value().to_string();
        let caret = self.prompt.read(cx).cursor();
        // The token is read again here, so a pick after the caret moved replaces the whole word it
        // sits in and leaves no tail behind.
        let Some((_, range, _)) = token(&text, caret) else {
            return;
        };
        let space = !text[range.end..]
            .chars()
            .next()
            .is_some_and(char::is_whitespace);
        let mut next = String::with_capacity(text.len() + choice.insert.len() + 1);
        next.push_str(&text[..range.start]);
        next.push_str(&choice.insert);
        if space {
            next.push(' ');
        }
        next.push_str(&text[range.end..]);
        let caret = range.start + choice.insert.len() + usize::from(space);
        self.prompt.update(cx, |prompt, cx| {
            prompt.set_value(next.clone(), window, cx);
            prompt.set_selected_range(caret..caret, cx);
        });
        // The click that picked may have taken the keyboard; the box takes it back.
        window.focus(&self.prompt.read(cx).focus_handle(cx), cx);
        draft::keep(&self.thread, next, Vec::new(), cx);
        self.command_hint = choice.hint.map(|hint| (choice.key, hint));
        self.dismissed = None;
        cx.notify();
    }

    // The one row a list draws at `index`, and whether it is the pick.
    pub(super) fn picker_line(&self, index: usize) -> Option<(Line, Option<Choice>, bool)> {
        let picker = self.picker.as_ref()?;
        match *picker.lines.get(index)? {
            Line::Header(group) => Some((Line::Header(group), None, false)),
            Line::Note(text) => Some((Line::Note(text), None, false)),
            Line::Row(row) => {
                let choice = picker.search.matches.get(row)?.clone();
                Some((Line::Row(row), Some(choice), picker.search.cursor == row))
            }
        }
    }
}

// A path with a space in it is quoted, so the token ends where the path does.
fn mention(path: &str) -> String {
    if path.chars().any(char::is_whitespace) {
        format!("@\"{path}\"")
    } else {
        format!("@{path}")
    }
}

#[cfg(test)]
#[path = "picker_test.rs"]
mod tests;
