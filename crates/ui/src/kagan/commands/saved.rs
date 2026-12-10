use std::rc::Rc;

use crate::design;
use crate::theme::{SpaceStep, TypeScale as _, space};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::command::{Command, CommandGroup, CommandItem};
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IndexPath, Sizable as _, StyledExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, DismissEvent, ElementId, Entity, FocusHandle,
    Focusable as _, InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Task, WeakEntity, Window, div, px,
    relative,
};
use kg_core::Workspace;
use kg_domain::{
    KeyPlatform, Op, OpError, OpResult, SavedPrompt, SavedPromptId, SavedPromptOp, TEXT_MAX,
    TITLE_MAX, unsafe_char,
};

use super::{CommandList, Content, Mode};
use crate::kagan::Kagan;
use crate::kagan::controls;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

pub(crate) const CONTEXT: &str = "SavedPrompts";
const UNEXPECTED: &str = "Saved prompts gave an unexpected answer.";
const NO_THREAD: &str = "No thread is shown.";
const DUPLICATE: &str = "A saved prompt with this title already exists.";

#[derive(Clone)]
pub(super) struct Draft {
    pub(super) title: Entity<InputState>,
    pub(super) body: Entity<TextareaState>,
    // The prompt this form edits. Empty for a new one.
    editing: Option<SavedPromptId>,
}

impl Kagan {
    pub(super) fn search_saved(
        &mut self,
        query: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(list) = self.commands.as_mut() else {
            return;
        };
        if list.mode != Mode::Saved {
            return;
        }
        list.failed = None;
        list.state
            .update(cx, |state, cx| state.set_loading(true, window, cx));
        let text = query.to_owned();
        let task = Workspace::dispatch(Op::SavedPrompt(SavedPromptOp::Search { text }), cx);
        list.search = cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            _ = this.update_in(cx, |this, window, cx| {
                let Some(list) = this.commands.as_mut() else {
                    return;
                };
                if list.mode != Mode::Saved {
                    return;
                }
                match result {
                    Ok(OpResult::SavedPrompts(prompts)) => {
                        list.prompts = prompts;
                        list.failed = None;
                    }
                    Ok(_) => list.failed = Some(UNEXPECTED.into()),
                    Err(error) => list.failed = Some(error.to_string().into()),
                }
                list.state
                    .update(cx, |state, cx| state.set_loading(false, window, cx));
                cx.notify();
            });
        });
        cx.notify();
    }

    // Escape unwinds one layer: the row menu first, then a draft, then the list.
    pub(super) fn back_out(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(list) = self.commands.as_mut()
            && list.menu.take().is_some()
        {
            let field = list.query.read(cx).focus_handle(cx);
            window.focus(&field, cx);
            cx.notify();
            return;
        }
        if self
            .commands
            .as_ref()
            .is_some_and(|list| list.draft.is_some())
        {
            self.cancel_draft(window, cx);
        } else {
            self.close_commands(window, cx);
        }
    }

    pub(super) fn new_saved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .commands
            .as_ref()
            .is_some_and(|list| list.mode == Mode::Saved && list.draft.is_none())
        {
            self.open_draft(None, window, cx);
        }
    }

    pub(super) fn star_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(prompt) = self.selected_prompt(cx) else {
            return;
        };
        self.set_star(prompt.id, !prompt.starred, window, cx);
    }

    pub(super) fn open_selected_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(prompt) = self.selected_prompt(cx) else {
            return;
        };
        self.open_saved_menu(&prompt, window, cx);
    }

    pub(super) fn edit_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(prompt) = self.selected_prompt(cx) else {
            return;
        };
        self.begin_edit(prompt, window, cx);
    }

    pub(super) fn delete_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(prompt) = self.selected_prompt(cx) else {
            return;
        };
        self.delete_saved(prompt.id, window, cx);
    }

    fn selected_prompt(&self, cx: &App) -> Option<SavedPrompt> {
        let list = self
            .commands
            .as_ref()
            .filter(|list| list.mode == Mode::Saved && list.draft.is_none())?;
        let row = list.state.read(cx).selected_index()?.row;
        list.prompts.get(row).cloned()
    }

    pub(super) fn begin_edit(
        &mut self,
        prompt: SavedPrompt,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_draft(Some(prompt), window, cx);
    }

    fn open_draft(
        &mut self,
        prompt: Option<SavedPrompt>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = cx.new(|cx| InputState::new(window, cx));
        let body = cx.new(|cx| {
            let mut state = TextareaState::new(window, cx).placeholder("Write the prompt…");
            state.set_auto_grow(6, 10, cx);
            state
        });
        if let Some(prompt) = &prompt {
            title.update(cx, |state, cx| state.set_value(&prompt.title, window, cx));
            body.update(cx, |state, cx| state.set_value(&prompt.body, window, cx));
        }
        let Some(list) = self.commands.as_mut() else {
            return;
        };
        list.failed = None;
        list.menu = None;
        list.draft = Some(Draft {
            title,
            body,
            editing: prompt.map(|prompt| prompt.id),
        });
        // The list hides behind the draft, so a search still narrows the titles the duplicate
        // rule reads: clear it and ask for every stored prompt again, remembering it for a cancel.
        list.query_before = Some(list.query.read(cx).value().to_string());
        list.query
            .update(cx, |state, cx| state.set_value("", window, cx));
        let handle = list
            .draft
            .as_ref()
            .map(|draft| draft.title.read(cx).focus_handle(cx));
        if let Some(handle) = handle {
            window.focus(&handle, cx);
        }
        self.search_saved("", window, cx);
        cx.notify();
    }

    pub(super) fn cancel_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(list) = self.commands.as_mut() else {
            return;
        };
        list.draft = None;
        list.failed = None;
        list.menu = None;
        let field = list.query.read(cx).focus_handle(cx);
        window.focus(&field, cx);
        // The search the draft hid comes back, so the list is where the person left it.
        if let Some(before) = list.query_before.take() {
            self.commands
                .as_mut()
                .expect("the list is open")
                .query
                .update(cx, |state, cx| state.set_value(&before, window, cx));
            self.search_saved(&before, window, cx);
        }
        cx.notify();
    }

    pub(super) fn save_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = self.commands.as_ref().and_then(|list| list.draft.clone()) else {
            return;
        };
        // Save is off and the footer says what it still needs, so nothing is sent for a draft
        // the store would refuse.
        if self
            .commands
            .as_ref()
            .is_some_and(|list| list.draft_waiting(&draft, cx).is_some())
        {
            return;
        }
        let title = draft.title.read(cx).value().to_string();
        let body = draft.body.read(cx).value().to_string();
        let adding = draft.editing.is_none();
        let op = match draft.editing {
            Some(id) => SavedPromptOp::Edit { id, title, body },
            None => SavedPromptOp::Add {
                title,
                body: Some(body),
                file: None,
            },
        };
        let task = Workspace::dispatch(Op::SavedPrompt(op), cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            _ = this.update_in(cx, |this, window, cx| {
                let Some(list) = this.commands.as_mut() else {
                    return;
                };
                match result {
                    Ok(OpResult::SavedPrompt(_)) => {
                        list.draft = None;
                        list.failed = None;
                        let query = list.query.read(cx).value().to_string();
                        this.search_saved(&query, window, cx);
                    }
                    Ok(_) => list.failed = Some(UNEXPECTED.into()),
                    // The only refusal left after the form's own checks is a title another window
                    // took first, so it comes back in the form's words and not the store's.
                    Err(OpError::Invalid(_)) if adding => {
                        list.failed = Some(DUPLICATE.into());
                    }
                    Err(error) => list.failed = Some(error.to_string().into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn set_star(
        &mut self,
        id: SavedPromptId,
        starred: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let task = Workspace::dispatch(Op::SavedPrompt(SavedPromptOp::Star { id, starred }), cx);
        self.after_saved(task, window, cx);
    }

    fn delete_saved(&mut self, id: SavedPromptId, window: &mut Window, cx: &mut Context<Self>) {
        let task = Workspace::dispatch(Op::SavedPrompt(SavedPromptOp::Delete { id }), cx);
        self.after_saved(task, window, cx);
        // The question about the delete is in the Questions panel, which the open list would cover.
        _ = self.close_commands(window, cx);
    }

    fn after_saved(
        &mut self,
        task: Task<std::result::Result<OpResult, OpError>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let query = self
            .commands
            .as_ref()
            .map_or_default(|list| list.query.read(cx).value().to_string());
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            _ = this.update_in(cx, |this, window, cx| {
                if let Err(error) = &result
                    && let Some(list) = this.commands.as_mut()
                {
                    list.failed = Some(error.to_string().into());
                    cx.notify();
                    return;
                }
                this.search_saved(&query, window, cx);
            });
        })
        .detach();
    }

    fn send_saved(&mut self, id: SavedPromptId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(thread_id) = self.shown_thread(cx) else {
            if let Some(list) = self.commands.as_mut() {
                list.failed = Some(NO_THREAD.into());
            }
            cx.notify();
            return;
        };
        let task = Workspace::dispatch(Op::SavedPrompt(SavedPromptOp::Send { id, thread_id }), cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            _ = this.update_in(cx, |this, window, cx| match result {
                Ok(_) => {
                    this.close_commands(window, cx);
                }
                Err(error) => {
                    if let Some(list) = this.commands.as_mut() {
                        list.failed = Some(error.to_string().into());
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    // The row's `…` menu: Star or Unstar, Edit and Delete, the three actions that act on one
    // prompt and not on the list's cursor.
    pub(super) fn open_saved_menu(
        &mut self,
        prompt: &SavedPrompt,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .commands
            .as_ref()
            .is_some_and(|list| list.menu.is_some())
        {
            return;
        }
        let kagan = cx.entity().downgrade();
        let keymap = Workspace::global(cx).read(cx).keymap().clone();
        let platform = KeyPlatform::host();
        let keys =
            |name: &str| super::strokes(&crate::kagan::keys::chord_for(name, &keymap, platform));
        let star_keys = keys("StarSavedPrompt");
        let edit_keys = keys("EditSavedPrompt");
        let delete_keys = keys("DeleteSavedPrompt");
        let opened = prompt.clone();
        let menu = PopupMenu::build(window, cx, move |menu, _, _| {
            let star = opened.starred;
            let star_id = opened.id.clone();
            let star_weak = kagan.clone();
            let edited = opened.clone();
            let edit_weak = kagan.clone();
            let delete_id = opened.id.clone();
            let delete_weak = kagan.clone();
            menu.item(
                menu_item(
                    format!("saved-prompt-star-action-{}", opened.id.0),
                    if star { "Unstar" } else { "Star" },
                    star_keys.clone(),
                )
                .on_click(move |_, window, cx| {
                    _ = star_weak.update(cx, |this, cx| {
                        this.set_star(star_id.clone(), !star, window, cx);
                    });
                }),
            )
            .item(
                menu_item(
                    format!("saved-prompt-edit-{}", opened.id.0),
                    "Edit",
                    edit_keys.clone(),
                )
                .on_click(move |_, window, cx| {
                    let prompt = edited.clone();
                    _ = edit_weak.update(cx, |this, cx| this.begin_edit(prompt, window, cx));
                }),
            )
            .item(
                menu_item(
                    format!("saved-prompt-delete-{}", opened.id.0),
                    "Delete",
                    delete_keys.clone(),
                )
                .on_click(move |_, window, cx| {
                    _ = delete_weak.update(cx, |this, cx| {
                        this.delete_saved(delete_id.clone(), window, cx);
                    });
                }),
            )
        });
        let dismiss = cx.subscribe_in(&menu, window, |this, _, _: &DismissEvent, _, cx| {
            if let Some(list) = this.commands.as_mut() {
                list.menu = None;
            }
            cx.notify();
        });
        menu.read(cx).focus_handle(cx).focus(window, cx);
        if let Some(list) = self.commands.as_mut() {
            list.menu = Some((menu, dismiss, prompt.id.clone()));
        }
        cx.notify();
    }
}

fn menu_item(id: String, label: &'static str, keys: Vec<gpui_kit::Keystroke>) -> PopupMenuItem {
    PopupMenuItem::element(move |_, cx| {
        controls::control(
            ElementId::Name(id.clone().into()),
            Facts {
                role: Role::MenuItem,
                ..Facts::button(label)
            },
            h_flex()
                .w_full()
                .min_w_0()
                .justify_between()
                .gap(px(space(SpaceStep::Md, cx)))
                .child(label)
                .children(keys.iter().cloned().map(Kbd::new)),
        )
    })
}

pub(super) fn view(
    list: &CommandList,
    this: &WeakEntity<Kagan>,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> Content {
    if let Some(draft) = &list.draft {
        return Content::Draft(draft_view(list, draft, this, window, cx));
    }
    let new_focus = crate::kagan::tab_stop(window, cx, "saved-prompt-new-focus");
    let menu_focus = crate::kagan::tab_stop(window, cx, "saved-prompt-menu-focus");
    let selected = list.state.read(cx).selected_index().map(|index| index.row);
    let query = list.query.read(cx).value().to_owned();
    let (command, page) = prompt_list(list, &query, this, selected, &new_focus, &menu_focus);
    Content::List(Box::new(command), page)
}

fn menu_for(list: &CommandList, id: &SavedPromptId) -> Option<Entity<PopupMenu>> {
    list.menu
        .as_ref()
        .filter(|(_, _, open)| open == id)
        .map(|(menu, _, _)| menu.clone())
}

fn prompt_list(
    list: &CommandList,
    query: &str,
    this: &WeakEntity<Kagan>,
    selected: Option<usize>,
    new_focus: &FocusHandle,
    menu_focus: &FocusHandle,
) -> (Command, usize) {
    let new_focus = new_focus.clone();
    let menu_focus = menu_focus.clone();
    let prompts = Rc::new(list.prompts.clone());
    let opened = prompts.clone();
    let sending = this.clone();
    let adding = this.clone();
    let empty = list.failed.clone().unwrap_or_else(|| {
        if query.is_empty() {
            "No saved prompts.".into()
        } else {
            "No saved prompt matches.".into()
        }
    });
    let notice = list.failed.clone();
    let query = list.query.clone();
    let count = list.prompts.len();
    let faded = f32::from(u16::try_from(count).unwrap_or(u16::MAX)) * design::ROW_TWO_LINE;
    let fade = if faded > super::HEIGHT {
        design::overlay::Fade::Cut
    } else {
        design::overlay::Fade::None
    };
    let page = super::page_rows(std::iter::repeat_n(design::ROW_TWO_LINE, count));
    let mut command = Command::new(&list.state)
        .searchable(false)
        .bordered(false)
        .max_h(px(super::HEIGHT))
        .header(move |_, window, cx| {
            let adding = adding.clone();
            let new_focus = new_focus.clone();
            v_flex()
                .id("saved-prompts-head")
                .px(px(space(SpaceStep::Sm, cx)))
                .pt(px(space(SpaceStep::Sm, cx)))
                .gap(px(space(SpaceStep::Sm, cx)))
                .child(
                    h_flex()
                        .items_center()
                        .justify_between()
                        .gap(px(space(SpaceStep::Sm, cx)))
                        .child(div().type_title(cx).font_semibold().child("Saved prompts"))
                        .child(new_button(adding, &new_focus)),
                )
                .children(notice_line(notice.clone(), cx))
                .child(
                    div()
                        .pb(px(space(SpaceStep::Sm, cx)))
                        .child(design::search_field(
                            "command-search",
                            Mode::Saved.search_name(),
                            &query,
                            window,
                            cx,
                        )),
                )
        })
        .empty(move |_, _, cx| {
            div()
                .id("saved-prompts-empty")
                .ui_container()
                .aria_label(empty.clone())
                .p(px(space(SpaceStep::Sm, cx)))
                .text_color(cx.theme().muted_foreground)
                .child(empty.clone())
        })
        .on_confirm(move |index: IndexPath, window, cx| {
            let Some(prompt) = opened.get(index.row).cloned() else {
                return;
            };
            _ = sending.update(cx, |this, cx| this.send_saved(prompt.id, window, cx));
        })
        .footer(move |_, _, cx| design::overlay::footer(None, fade, cx));
    let items: Vec<CommandItem> = prompts
        .iter()
        .cloned()
        .enumerate()
        .map(|(index, prompt)| {
            let menu = menu_for(list, &prompt.id);
            row(prompt, this, menu, selected == Some(index), &menu_focus)
        })
        .collect();
    command = command.group(CommandGroup::new().items(items));
    (command, page)
}

fn new_button(owner: WeakEntity<Kagan>, focus: &FocusHandle) -> AnyElement {
    let focus = focus.clone();
    div()
        .id("saved-prompt-new")
        .ui_report_as(Facts {
            focus: Some(focus.clone()),
            ..Facts::button("New saved prompt")
        })
        .key_context(CONTEXT)
        .child(
            Button::new("saved-prompt-new-button")
                .small()
                .ghost()
                .label("New saved prompt")
                .track_focus(&focus)
                .tab_stop(true)
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    _ = owner.update(cx, |this, cx| this.open_draft(None, window, cx));
                }),
        )
        .into_any_element()
}

fn row(
    prompt: SavedPrompt,
    this: &WeakEntity<Kagan>,
    menu: Option<Entity<PopupMenu>>,
    selected: bool,
    focus: &FocusHandle,
) -> CommandItem {
    let id = prompt.id.clone();
    let star_id = id.clone();
    let starred = prompt.starred;
    let menu_id = id.clone();
    let labelled = prompt.title.clone();
    let clicked_prompt = prompt.clone();
    let body_line = prompt.body.replace('\n', " ");
    let owner = this.clone();
    let focus = focus.clone();
    CommandItem::new()
        .label(prompt.title.clone())
        .child(move |_, cx| {
            let gap = px(space(SpaceStep::Sm, cx));
            let muted = cx.theme().muted_foreground;
            let star = div()
                .id(ElementId::Name(
                    format!("saved-prompt-star-{}", star_id.0).into(),
                ))
                .ui_observe_as(Facts::label(
                    "Star",
                    if starred { "starred" } else { "unstarred" },
                ))
                .w(px(space(SpaceStep::Sm, cx) * 2.))
                .flex()
                .flex_shrink_0()
                .justify_center()
                .children(
                    starred.then(|| Icon::new(IconName::StarFill).xsmall().text_color(muted)),
                );
            let menu_button = row_menu_button(
                &menu_id,
                clicked_prompt.clone(),
                &owner,
                menu.clone(),
                selected,
                &focus,
                cx,
            );
            h_flex()
                .id(ElementId::Name(format!("saved-prompt-{}", id.0).into()))
                .ui_observe_as(Facts {
                    value: Some(prompt.body.clone().into()),
                    ..Facts::button(labelled.clone())
                })
                .w_full()
                .min_w_0()
                .gap(gap)
                .items_center()
                .line_height(relative(1.2))
                .h(px(super::ROW_TWO_CONTENT))
                .child(star)
                .child(
                    v_flex()
                        .min_w_0()
                        .flex_1()
                        .child(
                            div()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(prompt.title.clone()),
                        )
                        .child(
                            div()
                                .type_caption(cx)
                                .text_color(muted)
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(body_line.clone()),
                        ),
                )
                .child(menu_button)
        })
}

fn row_menu_button(
    id: &SavedPromptId,
    prompt: SavedPrompt,
    owner: &WeakEntity<Kagan>,
    menu: Option<Entity<PopupMenu>>,
    selected: bool,
    focus: &FocusHandle,
    cx: &App,
) -> AnyElement {
    let focus = focus.clone();
    let owner = owner.clone();
    let opened = prompt;
    let open = menu.is_some();
    div()
        .id(ElementId::Name(
            format!("saved-prompt-menu-{}", id.0).into(),
        ))
        .ui_report_as(Facts {
            focus: Some(focus.clone()),
            ..Facts::button("Saved prompt actions")
        })
        .key_context(CONTEXT)
        .child(
            Button::new(ElementId::Name(
                format!("saved-prompt-menu-button-{}", id.0).into(),
            ))
            .small()
            .ghost()
            .icon(IconName::Ellipsis)
            .accessibility_label("Saved prompt actions")
            .tooltip("Saved prompt actions")
            .when(selected, |button| button.track_focus(&focus).tab_stop(true))
            .when(!selected, |button| button.tab_stop(false))
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                let prompt = opened.clone();
                let owner = owner.clone();
                _ = owner.update(cx, |this, cx| {
                    this.open_saved_menu(&prompt, window, cx);
                });
            }),
        )
        .when_some(menu, |wrap, menu| {
            wrap.child(controls::menu_popup_above(
                &menu,
                "saved-prompt-menu-layer",
                "saved-prompt-menu-popup",
                "Saved prompt actions",
            ))
        })
        .when(open, |wrap| wrap.bg(cx.theme().secondary))
        .into_any_element()
}

fn draft_view(
    list: &CommandList,
    draft: &Draft,
    this: &WeakEntity<Kagan>,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> AnyElement {
    let title = draft.title.clone();
    let body = draft.body.clone();
    let editing = draft.editing.is_some();
    let notice = notice_line(list.failed.clone(), cx);
    let gap = px(space(SpaceStep::Sm, cx));
    let body_text = body.read(cx).value().to_string();
    let waiting = list.draft_waiting(draft, cx);
    let title_focus = title.read(cx).focus_handle(cx);
    let body_focus = body.read(cx).focus_handle(cx);
    let title_field = design::Field::new("saved-prompt-title")
        .label("Title")
        .focused(title_focus.is_focused(window))
        .facts(Facts::input("Saved prompt title", &title, cx))
        .render(Input::new(&title).bordered(false).small(), cx);
    let body_field = design::Field::new("saved-prompt-body")
        .label("Text")
        .focused(body_focus.is_focused(window))
        .facts(Facts {
            role: gpui_kit::Role::TextInput,
            name: "Saved prompt text".into(),
            value: Some(body_text.into()),
            disabled: false,
            selected: None,
            focus: Some(body_focus),
            hint: None,
        })
        .render(Textarea::new(&body).bordered(false).small(), cx);
    let saving = this.clone();
    v_flex()
        .id("saved-prompt-draft")
        .max_h(px(super::HEIGHT))
        .capture_key_down(move |event: &KeyDownEvent, window, cx| {
            if event.keystroke.key == "enter" && event.keystroke.modifiers.secondary(cx) {
                cx.stop_propagation();
                _ = saving.update(cx, |this, cx| this.save_draft(window, cx));
            }
        })
        .child(draft_header(editing, this, window, cx))
        .child(
            v_flex()
                .flex_1()
                .min_h_0()
                .px(gap)
                .pt(gap)
                .gap(gap)
                .children(notice)
                .child(title_field)
                .child(body_field),
        )
        .child(draft_footer(waiting, this, window, cx))
        .into_any_element()
}

fn draft_header(
    editing: bool,
    this: &WeakEntity<Kagan>,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> AnyElement {
    let closing = this.clone();
    let back = crate::kagan::tab_stop(window, cx, "saved-prompt-back-focus");
    let gap = px(space(SpaceStep::Sm, cx));
    h_flex()
        .id("saved-prompt-head")
        .items_center()
        .gap(gap)
        .px(gap)
        .pt(gap)
        .child(
            div()
                .id("saved-prompt-back")
                .ui_report_as(Facts {
                    focus: Some(back.clone()),
                    ..Facts::button("Back")
                })
                .key_context(CONTEXT)
                .child(
                    Button::new("saved-prompt-back-button")
                        .small()
                        .ghost()
                        .icon(IconName::ChevronLeft)
                        .accessibility_label("Back")
                        .tooltip("Back")
                        .track_focus(&back)
                        .tab_stop(true)
                        .on_click(move |_, window, cx| {
                            _ = closing.update(cx, |this, cx| this.cancel_draft(window, cx));
                        }),
                ),
        )
        .child(div().type_title(cx).font_semibold().child(if editing {
            "Edit saved prompt"
        } else {
            "New saved prompt"
        }))
        .ui_container()
        .into_any_element()
}

// What the draft still waits on before Save can send it, in the words the footer shows. It covers
// every refusal the form's two fields can meet, including a title the list already holds, so the
// store answers only for a title another window takes between this render and Save.
impl CommandList {
    pub(super) fn draft_waiting(&self, draft: &Draft, cx: &App) -> Option<String> {
        let title = draft.title.read(cx).value();
        let body = draft.body.read(cx).value();
        waiting_on(&title, &body, &self.prompts, draft.editing.is_some())
    }
}

fn waiting_on(title: &str, body: &str, prompts: &[SavedPrompt], editing: bool) -> Option<String> {
    let title = title.trim();
    if title.is_empty() {
        return Some("A saved prompt needs a title.".to_owned());
    }
    if title.chars().count() > TITLE_MAX {
        return Some(format!(
            "A saved prompt title is at most {TITLE_MAX} characters."
        ));
    }
    if title.chars().any(unsafe_char) {
        return Some("A saved prompt title cannot hold a control or bidi character.".to_owned());
    }
    if body.trim().is_empty() || !body.chars().any(|c| !c.is_control()) {
        return Some("A saved prompt needs text.".to_owned());
    }
    if body.len() > TEXT_MAX {
        return Some(format!(
            "A saved prompt's text is at most {} MiB.",
            TEXT_MAX >> 20
        ));
    }
    // The store keeps one prompt per title, ignoring case. An edit keeps its own title.
    if !editing
        && prompts
            .iter()
            .any(|prompt| prompt.title.trim().eq_ignore_ascii_case(title))
    {
        return Some(DUPLICATE.to_owned());
    }
    None
}

fn draft_footer(
    waiting: Option<String>,
    this: &WeakEntity<Kagan>,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> AnyElement {
    let cancelling = this.clone();
    let saving = this.clone();
    let cancel_focus = crate::kagan::tab_stop(window, cx, "saved-prompt-cancel-focus");
    let save_focus = crate::kagan::tab_stop(window, cx, "saved-prompt-save-focus");
    let missing = waiting.is_some();
    let tail = h_flex()
        .items_center()
        .gap(px(space(SpaceStep::Sm, cx)))
        .children(waiting.as_ref().map(|text| {
            controls::hint(
                "saved-prompt-needs",
                text.clone(),
                cx.theme().muted_foreground,
                cx,
            )
        }))
        .child(
            div()
                .id("saved-prompt-cancel")
                .ui_report_as(Facts {
                    focus: Some(cancel_focus.clone()),
                    ..Facts::button("Cancel saved prompt")
                })
                .key_context(CONTEXT)
                .child(
                    Button::new("saved-prompt-cancel-button")
                        .small()
                        .ghost()
                        .label("Cancel")
                        .track_focus(&cancel_focus)
                        .tab_stop(true)
                        .on_click(move |_, window, cx| {
                            _ = cancelling.update(cx, |this, cx| this.cancel_draft(window, cx));
                        }),
                ),
        )
        .child(
            div()
                .id("saved-prompt-save")
                .ui_report_as(Facts {
                    focus: Some(save_focus.clone()),
                    disabled: missing,
                    hint: waiting.map(SharedString::from),
                    ..Facts::button("Save saved prompt")
                })
                .key_context(CONTEXT)
                .child(
                    Button::new("saved-prompt-save-button")
                        .small()
                        .primary()
                        .label("Save")
                        .disabled(missing)
                        .track_focus(&save_focus)
                        .tab_stop(!missing)
                        .on_click(move |_, window, cx| {
                            _ = saving.update(cx, |this, cx| this.save_draft(window, cx));
                        }),
                ),
        )
        .into_any_element();
    design::overlay::footer(Some(tail), design::overlay::Fade::None, cx)
}

fn notice_line(notice: Option<SharedString>, cx: &App) -> Option<AnyElement> {
    let notice = notice?;
    Some(
        div()
            .id("saved-prompt-notice")
            .ui_observe_as(Facts {
                role: gpui_kit::Role::Status,
                name: "Saved prompt notice".into(),
                value: Some(notice.clone()),
                disabled: false,
                selected: None,
                focus: None,
                hint: None,
            })
            .text_color(cx.theme().danger)
            .child(notice)
            .into_any_element(),
    )
}
