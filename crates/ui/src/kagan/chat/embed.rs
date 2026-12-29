use gpui::{
    AnyElement, App, Entity, Global, IntoElement, ParentElement as _, Styled as _, WeakEntity, div,
    px,
};
use kg_domain::ThreadId;
use kg_kit::component::v_flex;

use super::composer::COLUMN;
use crate::design;
use crate::design::geometry::chat::EMBED_INSET;
use crate::kagan::chat::view::{ChatRequest, ChatView};
use crate::kagan::main_window;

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

pub(super) fn centered(chat: &ChatView, cx: &App) -> bool {
    main_window::front(cx)
        .and_then(|(_, kagan)| super::center::shown_chat(kagan.read(cx)))
        .is_some_and(|center| center.read(cx).thread() == &chat.thread)
}

pub(super) fn reply_in_center(chat: WeakEntity<ChatView>) -> AnyElement {
    v_flex()
        .flex_none()
        .px(px(EMBED_INSET))
        .pb(px(EMBED_INSET))
        .child(
            div().max_w(px(COLUMN)).mx_auto().w_full().child(
                design::Button::secondary("chat-reply-in-center", "Reply in the center")
                    .tooltip("Focus the prompt box in the center")
                    .on_click(move |_, _, cx| {
                        _ = chat.update(cx, |_, cx| cx.emit(ChatRequest::FocusWork));
                    }),
            ),
        )
        .into_any_element()
}
