use super::history;
use super::words::end_line;
use crate::design::{self, SpaceStep, alpha, note::ComposerNote, space};
use crate::kagan::actions::SaveDiagnostics;
use crate::kagan::chat::composer::state::Shown;
use crate::kagan::chat::view::{ChatRequest, ChatView};
use crate::kagan::controls::{control, dispatch, menu_item};
use crate::kagan::start::state::Reuse;
use crate::theme::{SpaceScale as _, TypeScale as _};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;
use gpui::{
    AnyElement, App, Context, Focusable as _, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, Styled as _, Window, div, px,
};
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::input::{Paste, Textarea};
use kg_kit::component::menu::PopupMenuItem;
use kg_kit::component::{Sizable as _, h_flex, v_flex};
use kg_kit::icons::IconName;

pub(super) fn boxed(
    view: &mut ChatView,
    shown: &Shown,
    hint: &str,
    revealed: bool,
    action: Option<AnyElement>,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> AnyElement {
    let border = if shown.focused {
        cx.theme().ring
    } else {
        cx.theme().input
    };
    let empty = view.prompt.read(cx).value().trim().is_empty();
    let stopped = (!shown.turn.running() && !empty).then(|| {
        if shown.archived {
            "This thread is archived.".to_owned()
        } else {
            end_line(view, cx)
        }
    });
    let note = view
        .notice
        .clone()
        .or_else(|| view.page_problem().map(ComposerNote::failed))
        .or_else(|| stopped.map(ComposerNote::needs))
        .or_else(|| {
            view.command_hint(&view.prompt.read(cx).value())
                .map(ComposerNote::hint)
        });
    let refs = crate::kagan::chat::refs::row(&view.thread_refs, window, cx);
    let handoff = crate::kagan::chat::handoff::bar(view, window, cx);
    v_flex()
        .id("chat-box")
        .group("chat-box")
        .ui_container()
        .w_full()
        .p(px(space(SpaceStep::Md, cx)))
        .border_1()
        .border_color(border)
        .rounded(cx.theme().radius)
        .bg(cx.theme().secondary)
        .capture_action(cx.listener(|this, _: &Paste, window, cx| this.paste_files(window, cx)))
        .capture_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
            if event.keystroke.key.eq_ignore_ascii_case("v")
                && event.keystroke.modifiers.secondary(cx)
            {
                this.paste_files(window, cx);
            }
        }))
        .on_drop(
            cx.listener(|this, paths: &gpui::ExternalPaths, window, cx| {
                this.take_drop(paths, window, cx);
            }),
        )
        .children(handoff)
        .children(refs)
        .child(area(
            view,
            shown.archived || (!shown.turn.running() && view.handoff.is_none()),
            hint,
            cx,
        ))
        .children(history_strip(view, cx))
        .children(crate::kagan::chat::attach::row(view, window, cx))
        .children(note.map(|note| {
            let facts = crate::ui_registry::Facts::label(note.tone().word(), note.text());
            control(
                "chat-note",
                facts,
                crate::design::note::line("chat-note-line", &note, cx),
            )
            .into_any_element()
        }))
        .child(toolbar(view, shown, revealed, action, window, cx))
        .into_any_element()
}

fn history_strip(view: &ChatView, cx: &App) -> Option<AnyElement> {
    view.history.active()?;
    let entries = history::entries(&view.transcript.rows);
    let text = view.history.caption(&entries)?;
    Some(
        div()
            .id("chat-history")
            .ui_observe_as(Facts::label("History", text.clone()))
            .w_full()
            .flex()
            .items_center()
            .px(px(space(SpaceStep::Sm, cx)))
            .type_caption(cx)
            .text_color(cx.theme().muted_foreground)
            .child(text)
            .into_any_element(),
    )
}

fn area(
    view: &ChatView,
    stopped: bool,
    hint: &str,
    cx: &mut Context<ChatView>,
) -> impl IntoElement {
    let value = view.prompt.read(cx).value().to_string();
    div()
        .relative()
        .overflow_hidden()
        .pb(px(space(SpaceStep::Sm, cx)))
        .child(
            div()
                .id("chat-prompt")
                .ui_observe_as(Facts {
                    role: Role::TextInput,
                    name: "Prompt".into(),
                    value: Some(value.into()),
                    disabled: stopped,
                    selected: None,
                    focus: Some(view.prompt.read(cx).focus_handle(cx)),
                    hint: Some(hint.into()),
                })
                .child(
                    Textarea::new(&view.prompt)
                        .bordered(false)
                        .appearance(false)
                        .readonly(stopped)
                        .text_size(px(crate::theme::type_body(cx)))
                        .small(),
                ),
        )
}

fn toolbar(
    view: &mut ChatView,
    shown: &Shown,
    revealed: bool,
    action: Option<AnyElement>,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> AnyElement {
    let menu = if shown.turn.running() || shown.archived {
        None
    } else {
        more(view, window, cx)
    };
    let indicator = !view.transcript.options.is_empty()
        || view.handoff.is_some()
        || matches!(
            shown.turn,
            crate::kagan::chat::composer::state::Turn::Answering
        );
    let opacity = if revealed {
        alpha::SHOWN
    } else if indicator {
        alpha::FAINT
    } else {
        0.
    };
    let controls_focus = view.controls_focus.clone();
    h_flex()
        .items_center()
        .gap(px(space(SpaceStep::Sm, cx)))
        .min_w_0()
        .child(
            div()
                .id("chat-controls")
                .track_focus(&controls_focus)
                .flex()
                .items_center()
                .gap_sm(cx)
                .min_w_0()
                .opacity(opacity)
                .group_hover("chat-box", |row| row.opacity(alpha::SHOWN))
                .children(crate::kagan::chat::attach::plus(view, shown, window, cx))
                .children(crate::kagan::chat::mode::controls(view, shown, window, cx))
                .children(crate::kagan::header::prompt(window, cx))
                .children(menu)
                .ui_observe_as(Facts {
                    role: Role::Group,
                    value: Some(if revealed { "shown" } else { "hidden" }.into()),
                    ..Facts::button("Composer controls")
                }),
        )
        .child(div().flex_1())
        .children(action)
        .into_any_element()
}

pub(super) fn controls_revealed(
    view: &ChatView,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> bool {
    if view.popover.is_some() {
        return true;
    }
    view.prompt.read(cx).focus_handle(cx).is_focused(window)
        || view.controls_focus.contains_focused(window, cx)
}

fn more(view: &ChatView, window: &mut Window, cx: &mut Context<ChatView>) -> Option<AnyElement> {
    let reuse = Reuse::of(&view.thread, cx).is_some();
    let recovery = crate::HostClient::global(cx).recovery(&view.thread, cx);
    if !reuse && !recovery {
        return None;
    }
    let focus = crate::design::tab_stop(window, cx, "chat-more-focus");
    let chat = cx.weak_entity();
    Some(
        design::Button::quiet("chat-more", "More")
            .icon(IconName::Ellipsis)
            .tooltip("More")
            .focus(&focus)
            .menu(move |menu, _, _| {
                let menu = if reuse {
                    let chat = chat.clone();
                    menu.item(
                        PopupMenuItem::element(|_, _| {
                            menu_item("chat-new-thread", "New thread here…")
                        })
                        .on_click(move |_, _, cx| {
                            _ = chat.update(cx, |_, cx| cx.emit(ChatRequest::NewThreadHere));
                        }),
                    )
                } else {
                    menu
                };
                if recovery {
                    menu.item(
                        PopupMenuItem::element(|_, _| {
                            menu_item("chat-save-diagnostics", "Save diagnostics")
                        })
                        .on_click(dispatch(SaveDiagnostics)),
                    )
                } else {
                    menu
                }
            })
            .into_any_element(),
    )
}
