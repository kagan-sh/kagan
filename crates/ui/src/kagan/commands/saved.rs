pub(super) mod state;
mod view;

use crate::kagan::commands::saved::state::Draft;
use crate::kagan::{Kagan, chord};
pub(crate) use view::CONTEXT;
use view::menu_item;
pub(super) use view::view;

use gpui::{App, AppContext as _, Context, DismissEvent, Focusable as _, Task, Window};
use kg_domain::{
    KeyPlatform, Op, OpError, OpResult, SavedPrompt, SavedPromptId, SavedPromptOp, TEXT_MAX,
    TITLE_MAX, unsafe_char,
};
use kg_kit::component::input::{InputState, TextareaState};
use kg_kit::component::menu::PopupMenu;

use crate::kagan::commands::state::{CommandList, Mode};

const UNEXPECTED: &str = "Saved prompts gave an unexpected answer.";
const NO_THREAD: &str = "No thread is shown.";
const DUPLICATE: &str = "A saved prompt with this title already exists.";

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
        let now = cx.background_executor().now();
        let interval = super::search::SEARCH_DEBOUNCE;
        let rapid = !query.is_empty()
            && list.last_query.as_deref() != Some(query)
            && list
                .last_search
                .is_some_and(|at| now.saturating_duration_since(at) < interval);
        if !query.is_empty() {
            list.last_search = Some(now);
        }
        list.last_query = Some(query.to_owned());
        let wait = if rapid {
            interval
        } else {
            std::time::Duration::ZERO
        };
        list.search = cx.spawn_in(window, async move |this, cx| {
            if !wait.is_zero() {
                cx.background_executor().timer(wait).await;
            }
            let Ok(task) = cx.update(|_, cx| {
                crate::kagan::dispatch::send(Op::SavedPrompt(SavedPromptOp::Search { text }), cx)
            }) else {
                return;
            };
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
        let before = list.query_before.take();
        if let Some(before) = &before {
            list.query
                .update(cx, |state, cx| state.set_value(before, window, cx));
        }
        cx.notify();
        if let Some(before) = before {
            self.search_saved(&before, window, cx);
        }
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
        let task = crate::kagan::dispatch::send(Op::SavedPrompt(op), cx);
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
        let task =
            crate::kagan::dispatch::send(Op::SavedPrompt(SavedPromptOp::Star { id, starred }), cx);
        self.after_saved(task, window, cx);
    }

    fn delete_saved(&mut self, id: SavedPromptId, window: &mut Window, cx: &mut Context<Self>) {
        let task = crate::kagan::dispatch::send(Op::SavedPrompt(SavedPromptOp::Delete { id }), cx);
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
        let task = crate::kagan::dispatch::send(
            Op::SavedPrompt(SavedPromptOp::Send { id, thread_id }),
            cx,
        );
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
        let keymap = crate::HostClient::global(cx).keymap(cx);
        let platform = KeyPlatform::host();
        let keys = |name: &str| super::strokes(&chord::chord_for(name, &keymap, platform));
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
                    delete_keys,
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
