#[cfg(feature = "desktop")]
use gpui::App;
use gpui::{Context, Entity, Window};

use crate::kagan::Kagan;
use crate::kagan::chat::view::{ChatRequest, ChatView};
#[cfg(feature = "desktop")]
use crate::kagan::main_window;
use crate::kagan::screen::state::{Center, Shown};

pub(crate) fn shown_chat(kagan: &Kagan) -> Option<Entity<ChatView>> {
    match kagan.screen.current() {
        Center::Work(Shown::Chat(view)) => Some(view.clone()),
        _ => None,
    }
}

pub(crate) fn heard_chat(
    kagan: &mut Kagan,
    chat: &Entity<ChatView>,
    request: &ChatRequest,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) {
    match request {
        ChatRequest::Select(id) => kagan.select(id.clone(), window, cx),
        ChatRequest::Review(path) => kagan.open_review(path.clone().into(), window, cx),
        #[cfg(feature = "desktop")]
        ChatRequest::Link { url, event } => {
            crate::kagan::browser::links::activate_chat_link(kagan, url, event, window, cx);
        }
        ChatRequest::NewThreadHere => {
            let thread = chat.read(cx).thread().clone();
            kagan.new_thread_here(&thread, window, cx);
        }
        ChatRequest::MoveTo(project) => {
            let thread = chat.read(cx).thread().clone();
            kagan.move_thread(&thread, project.clone(), cx);
        }
        ChatRequest::FocusWork => kagan.focus_work(window, cx),
        ChatRequest::Copied(text) => Kagan::copied(text.clone(), Some(chat.downgrade()), cx),
        ChatRequest::Note(text) => {
            kagan.note = Some(text.clone().into());
            cx.notify();
        }
    }
}

#[cfg(feature = "desktop")]
pub(crate) fn attach_file(
    path: std::path::PathBuf,
    window: &mut Window,
    cx: &mut App,
) -> Result<(), kg_domain::OpError> {
    let Some((handle, kagan)) = main_window::front(cx) else {
        return Err(kg_domain::OpError::NotFound("no window has a chat".into()));
    };
    if handle != window.window_handle() {
        return Err(kg_domain::OpError::NotFound(
            "this window has no chat".into(),
        ));
    }
    let chat = kagan
        .update(cx, |kagan, _| shown_chat(kagan))
        .ok_or_else(|| kg_domain::OpError::NotFound("this screen has no chat".into()))?;
    chat.update(cx, |chat, cx| {
        chat.attach_paths(vec![path], window, cx);
    });
    Ok(())
}
