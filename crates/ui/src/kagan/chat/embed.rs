use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::v_flex;
use gpui_kit::{
    AnyElement, App, Entity, Global, InteractiveElement as _, IntoElement, ParentElement as _,
    Styled as _, WeakEntity, div, px,
};
use kg_domain::ThreadId;

use super::ChatView;
use super::composer::COLUMN;
use crate::kagan::Kagan;
use crate::kagan::Shown;
use crate::kagan::screen::Center;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

// Where a chat is drawn. The center's chat owns the window's keyboard; an embed never takes it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Place {
    Center,
    Embedded,
}

// The embedded chats on screen, oldest first. The center's chat is not here: the screen owns it.
#[derive(Default)]
struct Embeds {
    chats: Vec<(ThreadId, WeakEntity<ChatView>)>,
}

impl Global for Embeds {}

pub(super) fn register(thread: &ThreadId, chat: WeakEntity<ChatView>, cx: &mut App) {
    let embeds = cx.default_global::<Embeds>();
    embeds.chats.retain(|(_, seen)| seen.upgrade().is_some());
    embeds.chats.push((thread.clone(), chat));
}

// The first embed that shows this thread: the one that answers its draft when the center does
// not show it.
pub(crate) fn boxed(thread: &ThreadId, cx: &App) -> Option<Entity<ChatView>> {
    cx.try_global::<Embeds>()?
        .chats
        .iter()
        .filter(|(seen, _)| seen == thread)
        .find_map(|(_, chat)| chat.upgrade())
}

// The threads whose chat is on screen: the center's, then the embeds'.
pub(crate) fn shown_threads(center: Option<&ThreadId>, cx: &App) -> Vec<ThreadId> {
    let mut threads: Vec<ThreadId> = center.cloned().into_iter().collect();
    if let Some(embeds) = cx.try_global::<Embeds>() {
        threads.extend(
            embeds
                .chats
                .iter()
                .filter(|(_, chat)| chat.upgrade().is_some())
                .map(|(id, _)| id.clone()),
        );
    }
    threads
}

// The center's chat for this thread, when the center shows it.
pub(super) fn centered(chat: &ChatView, cx: &App) -> Option<Entity<ChatView>> {
    chat.kagan
        .upgrade()
        .and_then(|kagan| match kagan.read(cx).screen.current() {
            Center::Work(Shown::Chat(view)) if view.read(cx).thread() == &chat.thread => {
                Some(view.clone())
            }
            _ => None,
        })
}

pub(super) fn reply_in_center(kagan: &WeakEntity<Kagan>) -> AnyElement {
    let kagan = kagan.clone();
    v_flex()
        .flex_none()
        .px_4()
        .pb_4()
        .child(
            div().max_w(px(COLUMN)).mx_auto().w_full().child(
                div()
                    .id("chat-reply-in-center")
                    .ui_observe_as(Facts::button("Reply in the center"))
                    .child(
                        Button::new("chat-reply-in-center-button")
                            .small()
                            .outline()
                            .label("Reply in the center")
                            .tooltip("Focus the prompt box in the center")
                            .on_click(move |_, window, cx| {
                                _ = kagan.update(cx, |kagan, cx| kagan.focus_work(window, cx));
                            }),
                    ),
            ),
        )
        .into_any_element()
}
