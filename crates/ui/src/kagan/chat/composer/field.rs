use super::history;
use super::words::end_line;
use crate::design::{self, SpaceStep, alpha, note::ComposerNote, space};
use crate::kagan::actions::SaveDiagnostics;
use crate::kagan::chat::view::{ChatRequest, ChatView};
use crate::kagan::controls::{dispatch, menu_item};
use crate::kagan::start::state::Reuse;
use crate::theme::{SpaceScale as _, TypeScale as _};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;
use gpui::{
    AnyElement, App, Context, Focusable as _, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, Styled as _, Window, div, px,
};
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::h_flex;
use kg_kit::component::menu::PopupMenuItem;
use kg_kit::icons::IconName;
use kg_ui_shared::chat::composer::{ComposerShell, Shown, composer_shell};
use std::rc::Rc;
pub(super) fn boxed(
    view: &mut ChatView,
    shown: &Shown,
    hint: &str,
    revealed: bool,
    action: Option<AnyElement>,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> AnyElement {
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
    let history = history_strip(view, cx);
    let attachments = crate::kagan::chat::attach::row(view, window, cx);
    let stopped = shown.archived || (!shown.turn.running() && view.handoff.is_none());
    let toolbar = toolbar(view, shown, revealed, action, window, cx);
    let prompt = view.prompt.clone();
    let weak = cx.weak_entity();
    let paste = weak.clone();
    let key_paste = weak.clone();
    let drop = weak;
    composer_shell(
        ComposerShell {
            focused: shown.focused,
            prompt: &prompt,
            stopped,
            hint,
            handoff,
            refs,
            history,
            attachments,
            note,
            toolbar,
            on_paste: Rc::new(move |window, cx| {
                _ = paste.update(cx, |this, cx| this.paste_files(window, cx));
            }),
            on_key_down: Rc::new(move |event, window, cx| {
                if event.keystroke.key.eq_ignore_ascii_case("v")
                    && event.keystroke.modifiers.secondary(cx)
                {
                    _ = key_paste.update(cx, |this, cx| this.paste_files(window, cx));
                }
            }),
            on_drop: Rc::new(move |paths, window, cx| {
                _ = drop.update(cx, |this, cx| this.take_drop(paths, window, cx));
            }),
        },
        cx,
    )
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
        || matches!(shown.turn, kg_ui_shared::chat::composer::Turn::Answering);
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
