use crate::design;
use crate::design::geometry::pages;
use crate::kagan::commands::saved::state::Draft;
use crate::kagan::commands::state::{CommandList, Content, Mode};
use crate::kagan::{Kagan, controls};
use crate::theme::{SpaceStep, TypeScale as _, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, Context, ElementId, Entity, FocusHandle, Focusable as _,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, div, px, relative,
};
use kg_domain::{SavedPrompt, SavedPromptId};
use kg_kit::component::command::{Command, CommandGroup, CommandItem};
use kg_kit::component::input::{Input, Textarea};
use kg_kit::component::menu::{PopupMenu, PopupMenuItem};
use kg_kit::component::{
    ActiveTheme as _, Icon, IndexPath, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use kg_kit::icons::IconName;
use std::rc::Rc;

pub(crate) const CONTEXT: &str = "SavedPrompts";

pub(super) fn menu_item(
    id: String,
    label: &'static str,
    keys: Vec<gpui::Keystroke>,
) -> PopupMenuItem {
    PopupMenuItem::element(move |_, cx| {
        controls::menu_item_kbd(ElementId::Name(id.clone().into()), label, keys.clone(), cx)
    })
}

pub(in crate::kagan::commands) fn view(
    list: &CommandList,
    this: &WeakEntity<Kagan>,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> Content {
    if let Some(draft) = &list.draft {
        return Content::Draft(draft_view(list, draft, this, window, cx));
    }
    let new_focus = crate::design::tab_stop(window, cx, "saved-prompt-new-focus");
    let menu_focus = crate::design::tab_stop(window, cx, "saved-prompt-menu-focus");
    let selected = list.state.read(cx).selected_index().map(|index| index.row);
    let query = list.query.read(cx).value().clone();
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
    let fade = if faded > pages::COMMAND_HEIGHT {
        design::overlay::Fade::Cut
    } else {
        design::overlay::Fade::None
    };
    let page = crate::kagan::commands::page_rows(std::iter::repeat_n(design::ROW_TWO_LINE, count));
    let mut command = Command::new(&list.state)
        .searchable(false)
        .bordered(false)
        .max_h(px(pages::COMMAND_HEIGHT))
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
        .key_context(CONTEXT)
        .child(
            crate::design::Button::quiet("saved-prompt-new", "New saved prompt")
                .focus(&focus)
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    _ = owner.update(cx, |this, cx| this.open_draft(None, window, cx));
                }),
        )
        .into_any_element()
}

pub(super) fn row(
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
                .h(px(pages::COMMAND_ROW_TWO_CONTENT))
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
        .child({
            let mut trigger = crate::design::IconButton::new(
                format!("saved-prompt-menu-button-{}", id.0),
                IconName::Ellipsis,
                "Saved prompt actions",
            )
            .tooltip("Saved prompt actions")
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                let prompt = opened.clone();
                let owner = owner.clone();
                _ = owner.update(cx, |this, cx| {
                    this.open_saved_menu(&prompt, window, cx);
                });
            });
            if selected {
                trigger = trigger.focus(&focus);
            } else {
                trigger = trigger.skip_tab();
            }
            trigger
        })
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
            role: gpui::Role::TextInput,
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
        .max_h(px(pages::COMMAND_HEIGHT))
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
        .child(draft_footer(waiting.as_deref(), this, window, cx))
        .into_any_element()
}

fn draft_header(
    editing: bool,
    this: &WeakEntity<Kagan>,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> AnyElement {
    let closing = this.clone();
    let back = crate::design::tab_stop(window, cx, "saved-prompt-back-focus");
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
                    crate::design::IconButton::new(
                        "saved-prompt-back-button",
                        IconName::ChevronLeft,
                        "Back",
                    )
                    .tooltip("Back")
                    .focus(&back)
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

fn draft_footer(
    waiting: Option<&str>,
    this: &WeakEntity<Kagan>,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> AnyElement {
    let cancelling = this.clone();
    let saving = this.clone();
    let cancel_focus = crate::design::tab_stop(window, cx, "saved-prompt-cancel-focus");
    let save_focus = crate::design::tab_stop(window, cx, "saved-prompt-save-focus");
    let tail = h_flex()
        .items_center()
        .gap(px(space(SpaceStep::Sm, cx)))
        .children(waiting.map(|text| {
            controls::note(
                "saved-prompt-needs",
                text.to_owned(),
                cx.theme().muted_foreground,
                cx,
            )
        }))
        .child(
            div().key_context(CONTEXT).child(
                crate::design::Button::quiet("saved-prompt-cancel", "Cancel")
                    .focus(&cancel_focus)
                    .on_click(move |_, window, cx| {
                        _ = cancelling.update(cx, |this, cx| this.cancel_draft(window, cx));
                    }),
            ),
        )
        .child(div().key_context(CONTEXT).child({
            let mut save = crate::design::Button::primary("saved-prompt-save", "Save")
                .focus(&save_focus)
                .on_click(move |_, window, cx| {
                    _ = saving.update(cx, |this, cx| this.save_draft(window, cx));
                });
            if let Some(reason) = waiting {
                save = save.disabled(reason).skip_tab();
            }
            save
        }))
        .into_any_element();
    design::overlay::footer(Some(tail), design::overlay::Fade::None, cx)
}

fn notice_line(notice: Option<SharedString>, cx: &App) -> Option<AnyElement> {
    let notice = notice?;
    Some(
        div()
            .id("saved-prompt-notice")
            .ui_observe_as(Facts {
                role: gpui::Role::Status,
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
