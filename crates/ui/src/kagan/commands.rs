use crate::kagan::dispatch;
use std::rc::Rc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    Action, AnyElement, App, AppContext as _, Context, Entity, FocusHandle, Focusable as _,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, SharedString,
    Styled as _, Task, Window, actions, div,
};
use kg_domain::{Found, Op, WindowOp};
use kg_kit::base::actions::Cancel;
use kg_kit::component::command::{Command, CommandState};
use kg_kit::component::input::{Escape, InputEvent, InputState};
use kg_kit::component::{ActiveTheme as _, h_flex};

use super::Kagan;
use crate::design;
use crate::theme::TypeScale as _;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

mod catalog;
mod page;
pub(crate) mod saved;
mod search;
mod sheet;

use catalog::{commands, holds, key_item, strokes};
use page::{page, page_rows, search_row};

#[cfg(test)]
#[cfg(unix)]
pub(crate) use search::found;

actions!(
    kagan,
    [
        OpenCommandList,
        ShortcutSheet,
        SearchThreads,
        OpenSavedPrompts,
        StarSavedPrompt,
        NewSavedPrompt,
        EditSavedPrompt,
        DeleteSavedPrompt,
        SaveSavedPrompt,
        LayerNext,
        LayerPrevious,
        SavedPromptEnter,
    ]
);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Commands,
    Threads,
    Saved,
    Sheet,
}

impl Mode {
    fn placeholder(self) -> &'static str {
        match self {
            Self::Commands => "Type a command",
            Self::Threads => "Search threads…",
            Self::Saved => "Search saved prompts",
            Self::Sheet => "Type a name or a key",
        }
    }

    fn search_name(self) -> &'static str {
        match self {
            Self::Commands => "Search commands",
            Self::Threads => "Search threads",
            Self::Saved => "Search saved prompts",
            Self::Sheet => "Search keys",
        }
    }
}

pub(super) struct CommandList {
    state: Entity<CommandState>,
    query: Entity<InputState>,
    changes: gpui::Subscription,
    mode: Mode,
    back: Option<FocusHandle>,
    found: Vec<Found>,
    prompts: Vec<kg_domain::SavedPrompt>,
    draft: Option<saved::Draft>,
    // The search the draft hid, so cancelling the draft puts it back.
    query_before: Option<String>,
    failed: Option<SharedString>,
    search: Task<()>,
    menu: Option<(
        Entity<kg_kit::component::menu::PopupMenu>,
        gpui::Subscription,
        kg_domain::SavedPromptId,
    )>,
}

#[derive(Clone)]
enum Run {
    Action(Rc<dyn Action>),
    Op(Rc<Op>),
}

struct Entry {
    id: String,
    label: String,
    run: Run,
    off: Option<&'static str>,
    plugin: Option<String>,
    chord: Option<String>,
}

pub(super) fn perform(op: WindowOp, cx: &mut App) {
    let mode = match op {
        WindowOp::SearchThreads => Mode::Threads,
        WindowOp::SavedPrompts => Mode::Saved,
        WindowOp::ShortcutSheet => Mode::Sheet,
        _ => Mode::Commands,
    };
    let shown = super::show(cx);
    cx.spawn(async move |cx| {
        if shown.await.is_err() {
            return;
        }
        cx.update(|cx| {
            super::window::with_front(cx, |this, window, cx| this.open_commands(mode, window, cx));
        });
    })
    .detach();
}

pub(super) fn open_list(_: &OpenCommandList, _: &mut Window, cx: &mut App) {
    super::window::dispatch(WindowOp::CommandList, cx);
}

pub(super) fn open_sheet(_: &ShortcutSheet, _: &mut Window, cx: &mut App) {
    super::window::dispatch(WindowOp::ShortcutSheet, cx);
}

pub(super) fn search_threads(_: &SearchThreads, _: &mut Window, cx: &mut App) {
    super::window::dispatch(WindowOp::SearchThreads, cx);
}

pub(super) fn open_saved_prompts(_: &OpenSavedPrompts, _: &mut Window, cx: &mut App) {
    super::window::dispatch(WindowOp::SavedPrompts, cx);
}

// The two keys the welcome buttons do not already print, looked up from the live bindings.
pub(super) fn welcome_hints(cx: &App) -> AnyElement {
    let hints: Vec<String> = [
        ("Command list", &OpenCommandList as &dyn Action),
        ("All keys", &ShortcutSheet as &dyn Action),
    ]
    .into_iter()
    .filter_map(|(label, action)| {
        let keys = super::controls::bound_keys(action, cx);
        (!keys.is_empty()).then(|| format!("{label} {keys}"))
    })
    .collect();
    let text = hints.join(" · ");
    h_flex()
        .id("welcome-keys")
        .ui_observe_as(Facts::label("Welcome keys", text.clone()))
        .type_caption(cx)
        .text_color(cx.theme().muted_foreground)
        .child(text)
        .into_any_element()
}

impl Kagan {
    fn open_commands(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        // One panel at a time: the list takes the keyboard, so every chat's card or list goes.
        let embeds = super::chat::shown_threads(None, cx);
        let chats: Vec<_> = self
            .shown_chat()
            .into_iter()
            .chain(
                embeds
                    .iter()
                    .filter_map(|thread| super::chat::boxed(thread, cx)),
            )
            .collect();
        for chat in chats {
            chat.update(cx, |chat, cx| chat.close_panels(window, cx));
        }
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(mode.placeholder()));
        let changes = cx.subscribe_in(&query, window, |this, _, event, window, cx| {
            if matches!(event, InputEvent::Change) {
                this.query_changed(window, cx);
            }
        });
        let list = match self.commands.take() {
            Some(mut list) => {
                list.mode = mode;
                list.query = query;
                list.changes = changes;
                list.found.clear();
                list.prompts.clear();
                list.draft = None;
                list.failed = None;
                list.menu = None;
                list.search = Task::ready(());
                list
            }
            None => CommandList {
                state: cx.new(|cx| CommandState::new(window, cx)),
                query,
                changes,
                mode,
                back: window.focused(cx),
                found: Vec::new(),
                prompts: Vec::new(),
                draft: None,
                query_before: None,
                failed: None,
                search: Task::ready(()),
                menu: None,
            },
        };
        window.focus(&list.query.read(cx).focus_handle(cx), cx);
        if mode == Mode::Sheet {
            list.state
                .update(cx, |state, cx| state.set_selected_index(None, window, cx));
        }
        self.commands = Some(list);
        if mode == Mode::Saved {
            self.search_saved("", window, cx);
        }
        if mode == Mode::Threads {
            // The palette opens on the recent threads, not on "No threads match.".
            self.find_threads("", window, cx);
        }
        cx.notify();
    }

    // The layer's field changed: a list that asks the workspace for its rows searches again, and
    // a list that filters its own rows only has to be drawn again.
    fn query_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(list) = self.commands.as_ref() else {
            return;
        };
        let text = list.query.read(cx).value().to_string();
        match list.mode {
            Mode::Threads => self.find_threads(&text, window, cx),
            Mode::Saved => self.search_saved(&text, window, cx),
            Mode::Commands | Mode::Sheet => cx.notify(),
        }
    }

    pub(super) fn close_commands(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<FocusHandle> {
        let back = self
            .commands
            .take()?
            .back
            .unwrap_or_else(|| self.focus.clone());
        window.focus(&back, cx);
        cx.notify();
        Some(back)
    }

    fn run_entry(&mut self, run: Run, window: &mut Window, cx: &mut Context<Self>) {
        let Some(back) = self.close_commands(window, cx) else {
            return;
        };
        match run {
            Run::Action(action) => window.defer(cx, move |window, cx| {
                back.dispatch_action(action.as_ref(), window, cx);
            }),
            Run::Op(op) => dispatch::logged((*op).clone(), cx),
        }
    }
}

pub(super) enum Content {
    List(Box<Command>, usize),
    Draft(AnyElement),
}

#[derive(Clone, Copy)]
enum EnterAction {
    New,
    Menu,
    Back,
    Cancel,
    Save,
}

struct LayerKeys {
    stops: Vec<FocusHandle>,
    enter: Vec<(FocusHandle, EnterAction)>,
}

// One list for the Tab ring and the buttons that take Enter, so a new stop cannot be added to
// one without the other.
fn layer_keys(list: &CommandList, window: &mut Window, cx: &mut App) -> LayerKeys {
    let field = list.query.read(cx).focus_handle(cx);
    let entries: Vec<(FocusHandle, Option<EnterAction>)> = match (&list.mode, &list.draft) {
        (Mode::Saved, Some(draft)) => {
            let mut entries = vec![
                (
                    crate::design::tab_stop(window, cx, "saved-prompt-back-focus"),
                    Some(EnterAction::Back),
                ),
                (draft.title.read(cx).focus_handle(cx), None),
                (draft.body.read(cx).focus_handle(cx), None),
                (
                    crate::design::tab_stop(window, cx, "saved-prompt-cancel-focus"),
                    Some(EnterAction::Cancel),
                ),
            ];
            // A Save the draft still waits on takes no Tab: Enter there would do nothing.
            if list.draft_waiting(draft, cx).is_none() {
                entries.push((
                    crate::design::tab_stop(window, cx, "saved-prompt-save-focus"),
                    Some(EnterAction::Save),
                ));
            }
            entries
        }
        (Mode::Saved, None) => {
            let mut entries = vec![
                (
                    crate::design::tab_stop(window, cx, "saved-prompt-new-focus"),
                    Some(EnterAction::New),
                ),
                (field, None),
            ];
            // No row is selected on an empty list, so there is no `…` to stop on.
            if list.state.read(cx).selected_index().is_some() {
                entries.push((
                    crate::design::tab_stop(window, cx, "saved-prompt-menu-focus"),
                    Some(EnterAction::Menu),
                ));
            }
            entries
        }
        _ => vec![(field, None)],
    };
    let stops = entries.iter().map(|(handle, _)| handle.clone()).collect();
    let enter = entries
        .into_iter()
        .filter_map(|(handle, action)| action.map(|action| (handle, action)))
        .collect();
    LayerKeys { stops, enter }
}

// The card's frame and the keys every mode shares; the Tab ring and Enter targets stay with
// the mode's own key list.
fn layer_card(id: &'static str, mode: Mode, cx: &mut Context<Kagan>) -> gpui::Stateful<gpui::Div> {
    design::overlay::card(id, cx)
        .key_context("CommandList")
        .occlude()
        .when(mode == Mode::Saved, |this| {
            this.on_action(cx.listener(|this, _: &StarSavedPrompt, window, cx| {
                this.star_selected(window, cx);
            }))
            .on_action(cx.listener(|this, _: &NewSavedPrompt, window, cx| {
                this.new_saved(window, cx);
            }))
            .on_action(cx.listener(|this, _: &EditSavedPrompt, window, cx| {
                this.edit_selected(window, cx);
            }))
            .on_action(cx.listener(|this, _: &DeleteSavedPrompt, window, cx| {
                this.delete_selected(window, cx);
            }))
            .on_action(cx.listener(|this, _: &SaveSavedPrompt, window, cx| {
                this.save_draft(window, cx);
            }))
        })
        .capture_action(cx.listener(|this, _: &Cancel, window, cx| {
            this.back_out(window, cx);
            cx.stop_propagation();
        }))
        .capture_action(cx.listener(|this, _: &Escape, window, cx| {
            this.back_out(window, cx);
            cx.stop_propagation();
        }))
        .on_mouse_down_out(
            cx.listener(|this, event: &gpui::MouseDownEvent, window, cx| {
                // A toast is above the layer and its press is not a press outside the card.
                if let Some(stack) = crate::ui_registry::bounds(window, "toast-stack")
                    && stack.contains(&event.position)
                {
                    return;
                }
                this.close_commands(window, cx);
            }),
        )
}

pub(super) fn layer(
    kagan: &Kagan,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> Option<AnyElement> {
    let list = kagan.commands.as_ref()?;
    let this = cx.entity().downgrade();
    let sheet = list.mode == Mode::Sheet;
    let LayerKeys { stops, enter } = layer_keys(list, window, cx);
    let enter_this = cx.entity().downgrade();
    let content = match list.mode {
        Mode::Commands => {
            let (command, page) = commands(kagan, list, this, window, cx);
            Content::List(Box::new(command), page)
        }
        Mode::Threads => {
            let (command, page) = search::threads(list, this, cx);
            Content::List(Box::new(command), page)
        }
        Mode::Saved => saved::view(list, &this, window, cx),
        Mode::Sheet => {
            let (command, page) = sheet::view(list, this, cx);
            Content::List(Box::new(command), page)
        }
    };
    let paged = matches!(content, Content::List(..));
    let count = match &content {
        Content::List(_, page) => *page,
        Content::Draft(_) => 0,
    };
    let rows = list.state.clone();
    let field = list.query.read(cx).focus_handle(cx);
    let card = layer_card(
        if sheet {
            "shortcut-sheet"
        } else {
            "command-list"
        },
        list.mode,
        cx,
    )
    // The search field owns PageUp and PageDown and can only move its own cursor with them, so a
    // page of rows is out of reach until the card takes the keys first.
    .when(paged, move |card| {
        card.capture_key_down(move |event: &KeyDownEvent, window, cx| {
            let down = match event.keystroke.key.as_str() {
                "pagedown" => true,
                "pageup" => false,
                _ => return,
            };
            cx.stop_propagation();
            page(&rows, &field, count, down, window, cx);
        })
    })
    .on_action({
        let stops = stops.clone();
        move |_: &LayerNext, window: &mut Window, cx: &mut App| {
            super::focus_ring::step(&stops, false, window, cx);
        }
    })
    .on_action(move |_: &LayerPrevious, window, cx| {
        super::focus_ring::step(&stops, true, window, cx);
    })
    .on_action({
        let targets = enter.clone();
        let this = enter_this.clone();
        move |_: &SavedPromptEnter, window: &mut Window, cx: &mut App| {
            let Some(focused) = window.focused(cx) else {
                return;
            };
            let Some(action) = targets
                .iter()
                .find(|(handle, _)| *handle == focused)
                .map(|(_, action)| *action)
            else {
                return;
            };
            cx.stop_propagation();
            _ = this.update(cx, |this, cx| match action {
                EnterAction::New => this.new_saved(window, cx),
                EnterAction::Menu => this.open_selected_menu(window, cx),
                EnterAction::Back | EnterAction::Cancel => this.cancel_draft(window, cx),
                EnterAction::Save => this.save_draft(window, cx),
            });
        }
    })
    .ui_container();
    let body = match content {
        Content::List(command, _) => (*command).into_any_element(),
        Content::Draft(view) => view,
    };
    // A nested element carries the saved-prompt key scope, so the card's CommandList context
    // stays in the stack for its Tab ring.
    let body = if list.mode == Mode::Saved {
        div()
            .key_context(saved::CONTEXT)
            .child(body)
            .into_any_element()
    } else {
        body
    };
    let card = card.child(body);
    // The layer starts at the window's own origin now, so the card's 48 points are measured
    // from the body's top, below the title bar.
    let top = kg_kit::component::TITLE_BAR_HEIGHT;
    Some(design::overlay::frame(card, top, cx))
}

#[cfg(test)]
pub(crate) fn state(kagan: &Kagan) -> Option<Entity<CommandState>> {
    kagan.commands.as_ref().map(|list| list.state.clone())
}

#[cfg(test)]
pub(crate) fn search(kagan: &Kagan) -> Option<Entity<InputState>> {
    kagan.commands.as_ref().map(|list| list.query.clone())
}
