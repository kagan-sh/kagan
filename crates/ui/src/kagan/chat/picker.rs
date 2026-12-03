//! The prompt's two lists: `/` over the commands the agent advertised, and `@` over the thread
//! folder's files. Each is the token the person is typing, filtered as they type, and picking one
//! replaces that token with the command or the path. The keyboard stays in the box.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::v_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Focusable as _, InteractiveElement as _, IntoElement, ParentElement as _,
    Role, ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _, WeakEntity,
    Window, div, px,
};

use super::ChatView;
use super::draft;
use super::option_menu;
use crate::kagan::search::Search;
use crate::theme::{SpaceStep, TypeScale as _, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

const ROW: f32 = 32.;
const COMMAND: &str = "No command matches.";
const FILE: &str = "No file matches.";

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

    fn prefix(self) -> &'static str {
        match self {
            Self::Command => "command",
            Self::File => "file",
        }
    }

    // The line a list with nothing in it draws: only a file list can be unread.
    fn nothing(self, files: Option<&[String]>) -> &'static str {
        match (self, files) {
            (Self::Command, _) => "This agent offers no commands.",
            (Self::File, None) => "Reading files…",
            (Self::File, Some(_)) => "No files here.",
        }
    }
}

#[derive(Clone)]
pub(super) struct Choice {
    kind: Kind,
    /// The row's own name, the command or the path, so the id is stable across filters.
    key: String,
    label: String,
    detail: Option<String>,
    /// What replaces the token: the command or the path, then a space.
    insert: String,
    /// The agent's hint for the input a command takes.
    hint: Option<String>,
}

#[derive(Clone, Copy)]
enum Kind {
    Command,
    File,
}

pub(super) struct Picker {
    pub(super) trigger: Trigger,
    /// The token's range in the draft: from its trigger to the caret.
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) search: Search<Choice>,
    pub(super) scroll: ScrollHandle,
    empty: &'static str,
}

fn keeps(choice: &Choice, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    match choice.kind {
        Kind::Command => {
            fuzzy(&choice.label.to_lowercase(), needle)
                || choice
                    .detail
                    .as_deref()
                    .is_some_and(|detail| detail.to_lowercase().contains(needle))
        }
        Kind::File => choice.label.to_lowercase().contains(needle),
    }
}

// A command matches on letters in order, so `/co` finds `compact` and `context`.
fn fuzzy(name: &str, needle: &str) -> bool {
    let mut letters = name.chars();
    needle.chars().all(|want| letters.any(|have| have == want))
}

/// The token the caret ends, when it starts with `/` or `@` at a word boundary.
pub(super) fn token(text: &str, caret: usize) -> Option<(Trigger, usize, &str)> {
    let caret = caret.min(text.len());
    let before = &text[..caret];
    let start = before
        .char_indices()
        .rev()
        .find(|(_, ch)| ch.is_whitespace())
        .map_or(0, |(index, ch)| index + ch.len_utf8());
    let token = &text[start..caret];
    let trigger = Trigger::of(token.chars().next()?)?;
    Some((trigger, start, &token[1..]))
}

impl ChatView {
    // Every edit of the box asks the token under the caret whether it still starts a list. A
    // dismissed token stays closed until it changes.
    pub(super) fn track_picker(&mut self, cx: &mut Context<Self>) {
        let (text, caret) = {
            let prompt = self.prompt.read(cx);
            (prompt.value().to_string(), prompt.cursor())
        };
        let Some((trigger, start, query)) = token(&text, caret) else {
            self.picker = None;
            self.dismissed = None;
            return;
        };
        if self.dismissed.as_deref() == Some(&text[start..caret]) {
            self.picker = None;
            return;
        }
        self.dismissed = None;
        match self.picker.as_mut() {
            Some(picker) if picker.trigger == trigger => {
                picker.start = start;
                picker.end = caret;
                picker.search.search(query, keeps);
            }
            _ => self.open_picker(trigger, start, caret, query, cx),
        }
    }

    // The hint a picked command asks for, while the draft still leads with that command.
    pub(super) fn command_hint(&self, prompt: &str) -> Option<&str> {
        let (name, hint) = self.command_hint.as_ref()?;
        let command = format!("/{name}");
        let leads = prompt.trim_start().strip_prefix(&command)?;
        (leads.is_empty() || leads.starts_with(char::is_whitespace)).then_some(hint)
    }

    pub(super) fn open_picker(
        &mut self,
        trigger: Trigger,
        start: usize,
        end: usize,
        query: &str,
        cx: &mut Context<Self>,
    ) {
        let choices = match trigger {
            Trigger::Command => self.command_choices(),
            Trigger::File => self.file_choices(),
        };
        let empty = trigger.nothing(self.files.as_deref());
        let mut picker = Picker {
            trigger,
            start,
            end,
            search: Search::default(),
            scroll: ScrollHandle::new(),
            empty,
        };
        picker.search.set_all(choices, keeps);
        picker.search.search(query, keeps);
        self.picker = Some(picker);
        if trigger == Trigger::File && self.files.is_none() {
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
                detail: Some(command.description.clone()),
                insert: format!("/{} ", command.name),
                hint: command.hint.clone(),
            })
            .collect()
    }

    fn file_choices(&self) -> Vec<Choice> {
        self.files
            .as_deref()
            .into_iter()
            .flatten()
            .map(|path| Choice {
                kind: Kind::File,
                key: path.clone(),
                label: mention(path),
                detail: None,
                insert: format!("{} ", mention(path)),
                hint: None,
            })
            .collect()
    }

    // The folder's files arrive on the background executor; a list already open over them takes
    // them, and keeps the query it was given.
    fn load_files(&mut self, cx: &mut Context<Self>) {
        if self.files_task.is_some() {
            return;
        }
        let op = kg_domain::Op::Thread(kg_domain::ThreadOp::Files {
            id: self.thread.clone(),
        });
        let read = kg_core::Workspace::dispatch(op, cx);
        self.files_task = Some(cx.spawn(async move |this, cx| {
            let files: Vec<String> = match read.await {
                Ok(kg_domain::OpResult::Files(files)) => files
                    .into_iter()
                    .map(|path| path.to_string_lossy().into_owned())
                    .collect(),
                _ => Vec::new(),
            };
            _ = this.update(cx, |this, cx| {
                this.files_task = None;
                this.files = Some(files);
                let choices = this.file_choices();
                if let Some(picker) = this
                    .picker
                    .as_mut()
                    .filter(|picker| picker.trigger == Trigger::File)
                {
                    picker.empty = Trigger::File.nothing(this.files.as_deref());
                    picker.search.set_all(choices, keeps);
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn close_picker(&mut self, cx: &mut Context<Self>) {
        let Some(picker) = self.picker.take() else {
            return;
        };
        let text = self.prompt.read(cx).value().to_string();
        if let Some(dismissed) = text.get(picker.start..picker.end) {
            // Escape keeps the list closed until the token changes.
            self.dismissed = Some(dismissed.to_owned());
        }
        cx.notify();
    }

    // One key from the box while a list is open: it moves, picks, or closes, and never reaches the
    // text area or the window's own Escape.
    pub(super) fn picker_key(
        &mut self,
        keystroke: &gpui_kit::Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.picker.is_none() || !self.prompt.read(cx).focus_handle(cx).is_focused(window) {
            return false;
        }
        match keystroke.key.as_str() {
            "up" | "down" => {
                let step = if keystroke.key == "up" { -1 } else { 1 };
                if let Some(picker) = self.picker.as_mut() {
                    picker.search.move_by(step);
                    picker.scroll.scroll_to_item(picker.search.cursor);
                }
                cx.notify();
            }
            "enter" | "tab" => self.pick_picker(window, cx),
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
        let Some(picker) = self.picker.take() else {
            return;
        };
        let text = self.prompt.read(cx).value().to_string();
        let start = picker.start.min(text.len());
        let end = picker.end.clamp(start, text.len());
        let mut next = String::with_capacity(text.len() + choice.insert.len());
        next.push_str(&text[..start]);
        next.push_str(&choice.insert);
        next.push_str(&text[end..]);
        let caret = start + choice.insert.len();
        self.prompt.update(cx, |prompt, cx| {
            prompt.set_value(next.clone(), window, cx);
            prompt.set_selected_range(caret..caret, cx);
        });
        draft::keep(&self.thread, next, cx);
        self.command_hint = choice.hint.map(|hint| (choice.key, hint));
        self.dismissed = None;
        cx.notify();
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

pub(super) fn card(
    view: &ChatView,
    weak: &WeakEntity<ChatView>,
    cx: &mut Context<ChatView>,
) -> Option<AnyElement> {
    let picker = view.picker.as_ref()?;
    let rows: Vec<AnyElement> = picker
        .search
        .matches
        .iter()
        .enumerate()
        .map(|(index, choice)| row(picker, choice, index, weak, cx))
        .collect();
    let query = !picker.search.query.is_empty();
    let count = query.then(|| {
        option_menu::count(
            "chat-picker-count",
            picker.search.matches.len(),
            picker.search.all.len(),
            cx,
        )
    });
    let body = if rows.is_empty() {
        let note = if picker.search.all.is_empty() {
            picker.empty
        } else {
            match picker.trigger {
                Trigger::Command => COMMAND,
                Trigger::File => FILE,
            }
        };
        div()
            .id("chat-picker-empty")
            .ui_observe_as(Facts::label(note.to_owned(), note.to_owned()))
            .py_2()
            .px_2()
            .type_small(cx)
            .text_color(cx.theme().muted_foreground)
            .child(note)
            .into_any_element()
    } else {
        v_flex()
            .id("chat-picker-list")
            .track_scroll(&picker.scroll)
            .overflow_y_scrollbar()
            .flex_1()
            .min_h_0()
            .children(rows)
            .into_any_element()
    };
    let mut children = Vec::new();
    if let Some(count) = count {
        children.push(count);
    }
    children.push(body);
    Some(option_menu::overlay("chat-picker-overlay", cx, children))
}

fn row(
    picker: &Picker,
    choice: &Choice,
    index: usize,
    weak: &WeakEntity<ChatView>,
    cx: &mut Context<ChatView>,
) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let selected = picker.search.cursor == index;
    let label = SharedString::from(choice.label.clone());
    let clicked = weak.clone();
    div()
        .id(gpui_kit::ElementId::Name(
            format!("chat-{}-row-{}", picker.trigger.prefix(), choice.key).into(),
        ))
        .min_h(px(ROW))
        .py(px(space(SpaceStep::Xs, cx)))
        .w_full()
        .px_2()
        .flex()
        .items_center()
        .gap_2()
        .when(selected, |row| row.bg(cx.theme().list_hover))
        .on_click(move |_, window, cx| {
            _ = clicked.update(cx, |this, cx| this.pick_index(index, window, cx));
        })
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                        .child(label.clone()),
                )
                .children(choice.detail.clone().map(|detail| {
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .type_caption(cx)
                        .text_color(muted)
                        .child(detail)
                })),
        )
        .ui_observe_as(Facts {
            role: Role::MenuItem,
            selected: Some(selected),
            ..Facts::button(label)
        })
        .into_any_element()
}
