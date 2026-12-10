use crate::kagan::dispatch;
use std::rc::Rc;

use crate::theme::TypeScale as _;
use gpui_kit::base::actions::{Cancel, SelectDown, SelectUp};
use gpui_kit::component::command::{Command, CommandGroup, CommandItem, CommandState};
use gpui_kit::component::input::Escape;
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, IndexPath, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Action, AnyElement, App, AppContext as _, Context, ElementId, Entity, FocusHandle,
    Focusable as _, InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _,
    SharedString, Styled as _, Task, WeakEntity, Window, actions, div, px, relative,
};
use kg_domain::{Found, Link, Op, PluginOp, SHORTCUTS, SettingsOp, ShortcutWhen, WindowOp};
use kg_plugins::{CommandWhen, RunCommand};

use super::{Kagan, Shown};
use crate::design;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

pub(crate) mod saved;
mod search;
mod sheet;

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

const HEIGHT: f32 = 420.;

// The kit's command row adds 6 points above and below its content, so the overlay's rows take
// their 28 and 44 from these content heights plus that inset.
pub(super) const ROW_ONE_CONTENT: f32 = design::ROW_ONE_LINE - 12.;
pub(super) const ROW_TWO_CONTENT: f32 = design::ROW_TWO_LINE - 12.;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Commands,
    Threads,
    Saved,
    Sheet,
}

pub(super) struct CommandList {
    state: Entity<CommandState>,
    mode: Mode,
    back: Option<FocusHandle>,
    found: Vec<Found>,
    prompts: Vec<kg_domain::SavedPrompt>,
    draft: Option<saved::Draft>,
    failed: Option<SharedString>,
    search: Task<()>,
    menu: Option<(
        Entity<gpui_kit::component::menu::PopupMenu>,
        gpui_kit::Subscription,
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
    /// The chord the table binds, so a row shows its key even from another context.
    chord: Option<String>,
}

pub(super) fn perform(op: WindowOp, cx: &mut App) {
    let mode = match op {
        WindowOp::SearchThreads => Mode::Threads,
        WindowOp::SavedPrompts => Mode::Saved,
        WindowOp::ShortcutSheet => Mode::Sheet,
        _ => Mode::Commands,
    };
    if super::show(cx).is_err() {
        return;
    }
    super::window::with_front(cx, |this, window, cx| this.open_commands(mode, window, cx));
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
        let list = match self.commands.take() {
            Some(mut list) => {
                list.mode = mode;
                list.found.clear();
                list.prompts.clear();
                list.draft = None;
                list.failed = None;
                list.menu = None;
                list.search = Task::ready(());
                list.state
                    .update(cx, |state, cx| state.set_query("", window, cx));
                list
            }
            None => CommandList {
                state: cx.new(|cx| CommandState::new(window, cx)),
                mode,
                back: window.focused(cx),
                found: Vec::new(),
                prompts: Vec::new(),
                draft: None,
                failed: None,
                search: Task::ready(()),
                menu: None,
            },
        };
        list.state.update(cx, |state, cx| state.focus(window, cx));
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
    List(Box<Command>),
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
    let entries: Vec<(FocusHandle, Option<EnterAction>)> = match (&list.mode, &list.draft) {
        (Mode::Saved, Some(draft)) => vec![
            (
                super::tab_stop(window, cx, "saved-prompt-back-focus"),
                Some(EnterAction::Back),
            ),
            (draft.title.read(cx).focus_handle(cx), None),
            (draft.body.read(cx).focus_handle(cx), None),
            (
                super::tab_stop(window, cx, "saved-prompt-cancel-focus"),
                Some(EnterAction::Cancel),
            ),
            (
                super::tab_stop(window, cx, "saved-prompt-save-focus"),
                Some(EnterAction::Save),
            ),
        ],
        (Mode::Saved, None) => {
            let mut entries = vec![
                (
                    super::tab_stop(window, cx, "saved-prompt-new-focus"),
                    Some(EnterAction::New),
                ),
                (list.state.read(cx).focus_handle(cx), None),
            ];
            // No row is selected on an empty list, so there is no `…` to stop on.
            if list.state.read(cx).selected_index().is_some() {
                entries.push((
                    super::tab_stop(window, cx, "saved-prompt-menu-focus"),
                    Some(EnterAction::Menu),
                ));
            }
            entries
        }
        _ => vec![(list.state.read(cx).focus_handle(cx), None)],
    };
    let stops = entries.iter().map(|(handle, _)| handle.clone()).collect();
    let enter = entries
        .into_iter()
        .filter_map(|(handle, action)| action.map(|action| (handle, action)))
        .collect();
    LayerKeys { stops, enter }
}

fn layer_step(stops: &[FocusHandle], backwards: bool, window: &mut Window, cx: &mut App) {
    if stops.is_empty() {
        return;
    }
    let at = window
        .focused(cx)
        .and_then(|focused| stops.iter().position(|stop| *stop == focused));
    let next = match (at, backwards) {
        (Some(at), false) => (at + 1) % stops.len(),
        (Some(at), true) => (at + stops.len() - 1) % stops.len(),
        (None, false) => 0,
        (None, true) => stops.len() - 1,
    };
    window.focus(&stops[next], cx);
}

// The card's frame and the keys every mode shares; the Tab ring and Enter targets stay with
// the mode's own key list.
fn layer_card(
    id: &'static str,
    mode: Mode,
    cx: &mut Context<Kagan>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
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
            cx.listener(|this, event: &gpui_kit::MouseDownEvent, window, cx| {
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
        Mode::Commands => Content::List(Box::new(commands(kagan, list, this, window, cx))),
        Mode::Threads => Content::List(Box::new(search::threads(list, this, cx))),
        Mode::Saved => saved::view(list, &this, window, cx),
        Mode::Sheet => Content::List(Box::new(sheet::view(list, this, cx))),
    };
    // A draft's Textarea keeps the page keys for its own text; only a list takes them for its rows.
    let paged = matches!(content, Content::List(_));
    let rows = list.state.clone();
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
            page(&rows, down, window, cx);
        })
    })
    .on_action({
        let stops = stops.clone();
        move |_: &LayerNext, window: &mut Window, cx: &mut App| {
            layer_step(&stops, false, window, cx);
        }
    })
    .on_action(move |_: &LayerPrevious, window, cx| {
        layer_step(&stops, true, window, cx);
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
        Content::List(command) => (*command).into_any_element(),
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
    let top = gpui_kit::component::TITLE_BAR_HEIGHT;
    Some(design::overlay::frame(card, top, cx))
}

// The kit's `SelectUp` and `SelectDown` wrap around the list, so ten of them would turn PageUp on
// a fresh list into a jump to its last row. Page one row at a time and give back the step that
// wraps, so both keys stop at the ends. Up from no row lands on the first row.
fn page(list: &Entity<CommandState>, down: bool, window: &mut Window, cx: &mut App) {
    let handle = list.read(cx).focus_handle(cx);
    if !down && list.read(cx).selected_index().is_none() {
        handle.dispatch_action(&SelectDown, window, cx);
        return;
    }
    let (step, back): (&dyn Action, &dyn Action) = if down {
        (&SelectDown, &SelectUp)
    } else {
        (&SelectUp, &SelectDown)
    };
    for _ in 0..design::PAGE_ROWS {
        let before = list.read(cx).selected_index();
        handle.dispatch_action(step, window, cx);
        let after = list.read(cx).selected_index();
        if after == before {
            return;
        }
        if let Some(before) = before
            && after.is_some_and(|after| wrapped(after, before, down))
        {
            handle.dispatch_action(back, window, cx);
            return;
        }
    }
}

fn wrapped(after: IndexPath, before: IndexPath, down: bool) -> bool {
    let key = |path: IndexPath| (path.section, path.row);
    if down {
        key(after) < key(before)
    } else {
        key(after) > key(before)
    }
}

fn commands(
    kagan: &Kagan,
    list: &CommandList,
    this: WeakEntity<Kagan>,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> Command {
    let groups = entries(kagan, cx);
    let back = list.back.clone().unwrap_or_else(|| kagan.focus.clone());
    let keymap = kg_core::Workspace::global(cx).read(cx).keymap().clone();
    let open = super::keys::chord_for("OpenCommandList", &keymap, kg_domain::KeyPlatform::host());
    let runs: Rc<Vec<Vec<Run>>> = Rc::new(
        groups
            .iter()
            .map(|(_, entries)| entries.iter().map(|entry| entry.run.clone()).collect())
            .collect(),
    );
    let fade = if groups
        .iter()
        .map(|(_, entries)| {
            24. + entries
                .iter()
                .map(|entry| if entry.off.is_some() { 44. } else { 28. })
                .sum::<f32>()
        })
        .sum::<f32>()
        > HEIGHT
    {
        design::overlay::Fade::Cut
    } else {
        design::overlay::Fade::None
    };
    let command =
        groups
            .into_iter()
            .fold(Command::new(&list.state), |command, (title, entries)| {
                let items = entries.into_iter().map(|entry| {
                    let keys = match (&entry.chord, &entry.run) {
                        (Some(chord), _) => strokes(chord),
                        (None, Run::Action(action)) => window
                            .highest_precedence_binding_for_action_in(action.as_ref(), &back)
                            .map_or_default(|binding| {
                                binding
                                    .keystrokes()
                                    .iter()
                                    .map(|key| key.inner().clone())
                                    .collect()
                            }),
                        _ => Vec::new(),
                    };
                    command_item(entry, keys)
                });
                command.group(CommandGroup::new().label(title).items(items))
            });
    let footer_key = strokes(&open).into_iter().next();
    command
        .bordered(false)
        .max_h(px(HEIGHT))
        .placeholder("Type a command")
        .footer(move |_, _, cx| {
            let muted = cx.theme().muted_foreground;
            let keys = footer_key.clone();
            let trailing = h_flex()
                .id("command-list-footer")
                .ui_observe_as(Facts::label(
                    "Command list key",
                    super::controls::keys_text(footer_key.iter()),
                ))
                .items_center()
                .gap(px(6.))
                .child(div().type_caption(cx).text_color(muted).child("This list"))
                .children(keys.map(Kbd::new))
                .into_any_element();
            design::overlay::footer(Some(trailing), fade, cx)
        })
        .on_confirm(move |index: IndexPath, window, cx| {
            let Some(run) = runs
                .get(index.section)
                .and_then(|runs| runs.get(index.row))
                .cloned()
            else {
                return;
            };
            _ = this.update(cx, |this, cx| this.run_entry(run, window, cx));
        })
}

pub(super) fn strokes(chord: &str) -> Vec<gpui_kit::Keystroke> {
    chord
        .split_whitespace()
        .filter_map(|key| kg_core::parse_key(key).ok())
        .collect()
}

fn command_item(entry: Entry, keys: Vec<gpui_kit::Keystroke>) -> CommandItem {
    let Entry {
        id,
        label,
        off,
        plugin,
        ..
    } = entry;
    key_item(
        "command",
        &id,
        &label,
        keys,
        off,
        plugin.map(SharedString::from).into_iter().collect(),
    )
}

/// One label and its keys, which the command list and the shortcut sheet both draw.
pub(super) fn key_item(
    prefix: &str,
    id: &str,
    label: &str,
    keys: Vec<gpui_kit::Keystroke>,
    off: Option<&'static str>,
    keywords: Vec<SharedString>,
) -> CommandItem {
    let text = crate::kagan::controls::keys_text(&keys);
    let (prefix, id, label) = (prefix.to_owned(), id.to_owned(), label.to_owned());
    CommandItem::new()
        .label(label.clone())
        .keywords(keywords)
        .disabled(off.is_some())
        .child(move |_, cx| {
            let muted = cx.theme().muted_foreground;
            h_flex()
                .id(ElementId::Name(format!("{prefix}-{id}").into()))
                .ui_observe_as(Facts {
                    value: Some(text.clone().into()),
                    disabled: off.is_some(),
                    hint: off.map(SharedString::from),
                    ..Facts::button(label.clone())
                })
                .w_full()
                .gap_2()
                .justify_between()
                .line_height(relative(1.2))
                .h(px(if off.is_some() {
                    ROW_TWO_CONTENT
                } else {
                    ROW_ONE_CONTENT
                }))
                .child(
                    v_flex()
                        .min_w_0()
                        .child(
                            div()
                                .text_ellipsis()
                                .when(off.is_some(), |row| row.text_color(muted))
                                .child(label.clone()),
                        )
                        .children(
                            off.map(|off| div().type_caption(cx).text_color(muted).child(off)),
                        ),
                )
                .child(
                    h_flex()
                        .gap_1()
                        .flex_shrink_0()
                        .children(keys.iter().cloned().map(key_cap)),
                )
        })
}

/// One key's cap. Escape gets its word, because its glyph reads as an undo arrow.
fn key_cap(stroke: gpui_kit::Keystroke) -> Kbd {
    if stroke.key == "escape" && !stroke.modifiers.modified() {
        Kbd::label("Esc")
    } else {
        Kbd::new(stroke)
    }
}

// Why a command cannot run in the window as it is now, said on its row.
fn why_off(when: ShortcutWhen, kagan: &Kagan, cx: &App) -> Option<&'static str> {
    match when {
        ShortcutWhen::Review if kagan.screen.review().is_none() => Some("Open a review first."),
        ShortcutWhen::NewThread if !matches!(kagan.screen.shown(), Shown::Start(_)) => {
            Some("Open New thread first.")
        }
        ShortcutWhen::Thread if kagan.shown_thread(cx).is_none() => Some("Open a thread first."),
        ShortcutWhen::Chat
            if !kagan.shown_thread(cx).is_some_and(|id| {
                kagan
                    .record(&id, cx)
                    .is_some_and(|thread| thread.link == Link::Acp)
            }) =>
        {
            Some("Open a chat first.")
        }
        ShortcutWhen::SavedPrompts => Some("Open Saved prompts first."),
        _ => None,
    }
}

fn entries(kagan: &Kagan, cx: &mut Context<Kagan>) -> Vec<(String, Vec<Entry>)> {
    let thread = kagan.shown_thread(cx).is_some();
    let project = kagan.shown_project(cx).is_some();
    let mut groups: Vec<(String, Vec<Entry>)> = GROUPS
        .iter()
        .map(|group| ((*group).to_owned(), Vec::new()))
        .collect();
    let mut add = |group: &str,
                   id: &str,
                   label: &str,
                   off: Option<&'static str>,
                   run: Run,
                   chord: Option<String>| {
        if let Some((_, entries)) = groups.iter_mut().find(|(title, _)| title == group) {
            entries.push(Entry {
                id: id.to_owned(),
                label: label.to_owned(),
                off,
                run,
                plugin: None,
                chord,
            });
        }
    };
    let keymap = kg_core::Workspace::global(cx).read(cx).keymap().clone();
    let platform = kg_domain::KeyPlatform::host();
    for shortcut in SHORTCUTS {
        let Ok(action) = cx.build_action(shortcut.action, None) else {
            continue;
        };
        let chord = super::keys::chord_for(shortcut.name, &keymap, platform);
        add(
            shortcut.command_group.title(),
            shortcut.name,
            shortcut.label,
            why_off(shortcut.when, kagan, cx),
            Run::Action(action.into()),
            Some(chord),
        );
    }
    for (group, id, label, when, action) in menu_keys() {
        add(
            group,
            id,
            label,
            why_off(when, kagan, cx),
            Run::Action(action),
            None,
        );
    }
    add(
        "Plugins",
        "ManagePlugins",
        "Manage plugins",
        None,
        Run::Op(Rc::new(Op::Settings(SettingsOp::Plugins))),
        None,
    );
    add(
        "Plugins",
        "NewPlugin",
        "New plugin…",
        None,
        Run::Op(Rc::new(Op::Plugin(PluginOp::Start))),
        None,
    );
    for (plugin, name, commands) in super::settings::plugin_commands(cx) {
        let refused = crate::plugins::refused(cx);
        let entries = commands
            .into_iter()
            .map(|command| {
                let action = command.action();
                let key = command
                    .key
                    .clone()
                    .filter(|_| !refused.iter().any(|refused| refused.action == action));
                Entry {
                    id: format!("{}-{}", plugin.0, command.id),
                    label: command.title.clone(),
                    off: match command.when {
                        CommandWhen::Thread if !thread => Some("Open a thread first."),
                        CommandWhen::Project if !project => Some("Choose a project first."),
                        _ => None,
                    },
                    run: Run::Action(Rc::new(RunCommand::new(plugin.clone(), command.id.clone()))),
                    plugin: Some(name.clone()),
                    chord: key,
                }
            })
            .collect();
        groups.push((name, entries));
    }
    groups.retain(|(_, entries)| !entries.is_empty());
    groups
}

const GROUPS: [&str; 6] = [
    "Threads",
    "New thread",
    "Review",
    "Window",
    "Settings",
    "Plugins",
];

type Keyless = (
    &'static str,
    &'static str,
    &'static str,
    ShortcutWhen,
    Rc<dyn Action>,
);

/// The actions with no row in `SHORTCUTS`: the macOS menu keys and the toast's focus.
fn menu_keys() -> [Keyless; 7] {
    [
        (
            "Window",
            "FocusLatestToast",
            "Focus latest toast",
            ShortcutWhen::Always,
            Rc::new(super::FocusLatestToast),
        ),
        (
            "Window",
            "Minimize",
            "Minimize",
            ShortcutWhen::Always,
            Rc::new(super::menus::Minimize),
        ),
        (
            "Window",
            "Zoom",
            "Zoom",
            ShortcutWhen::Always,
            Rc::new(super::menus::Zoom),
        ),
        (
            "Window",
            "Hide",
            "Hide kagan",
            ShortcutWhen::Always,
            Rc::new(super::menus::Hide),
        ),
        (
            "Window",
            "HideOthers",
            "Hide others",
            ShortcutWhen::Always,
            Rc::new(super::menus::HideOthers),
        ),
        (
            "Window",
            "Close",
            "Close window",
            ShortcutWhen::Always,
            Rc::new(super::menus::Close),
        ),
        (
            "Window",
            "Quit",
            "Quit kagan",
            ShortcutWhen::Always,
            Rc::new(super::menus::Quit),
        ),
    ]
}

#[cfg(test)]
pub(crate) fn state(kagan: &Kagan) -> Option<Entity<CommandState>> {
    kagan.commands.as_ref().map(|list| list.state.clone())
}
