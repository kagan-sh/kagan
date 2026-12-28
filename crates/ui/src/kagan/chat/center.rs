#[cfg(feature = "desktop")]
use gpui::App;
use gpui::{Context, Entity, Window};

use crate::kagan::Kagan;
use crate::kagan::chat::view::{ChatRequest, ChatView};
#[cfg(feature = "desktop")]
use crate::kagan::main_window;
use crate::kagan::screen::state::{Center, Shown};

impl Kagan {
    pub(crate) fn shown_chat(&self) -> Option<Entity<ChatView>> {
        match self.screen.current() {
            Center::Work(Shown::Chat(view)) => Some(view.clone()),
            _ => None,
        }
    }

    pub(crate) fn heard_chat(
        &mut self,
        chat: &Entity<ChatView>,
        request: &ChatRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match request {
            ChatRequest::Select(id) => self.select(id.clone(), window, cx),
            ChatRequest::Review(path) => self.open_review(path.clone().into(), window, cx),
            #[cfg(feature = "desktop")]
            ChatRequest::Link { url, event } => self.activate_chat_link(url, event, window, cx),
            ChatRequest::NewThreadHere => {
                let thread = chat.read(cx).thread().clone();
                self.new_thread_here(&thread, window, cx);
            }
            ChatRequest::MoveTo(project) => {
                let thread = chat.read(cx).thread().clone();
                self.move_thread(&thread, project.clone(), cx);
            }
            ChatRequest::FocusWork => self.focus_work(window, cx),
            ChatRequest::Copied(text) => Self::copied(text.clone(), Some(chat.downgrade()), cx),
            ChatRequest::Note(text) => {
                self.note = Some(text.clone().into());
                cx.notify();
            }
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
        .update(cx, |kagan, _| kagan.shown_chat())
        .ok_or_else(|| kg_domain::OpError::NotFound("this screen has no chat".into()))?;
    chat.update(cx, |chat, cx| {
        chat.attach_paths(vec![path], window, cx);
    });
    Ok(())
}
