use crate::kagan::chat::view::ComposerMenu;
use gpui::App;
use kg_domain::ThreadId;
mod above;
pub(super) mod actions;
mod attach;
mod card;
pub(crate) mod center;
mod composer;
pub(crate) mod draft;
mod edit;
mod embed;
#[cfg(feature = "desktop")]
mod fence;
mod handoff;
mod host;
mod log;
mod menu;
mod mode;
mod mode_switch;
mod option_menu;
mod picker;
pub(crate) mod project;
#[cfg(feature = "desktop")]
pub(crate) mod prototype;
mod queue;
mod refs;
mod render;
mod search;
mod state;
mod thread_option;
pub(crate) mod view;
pub(crate) use crate::kagan::chat::view::Place;
#[cfg(feature = "desktop")]
pub(crate) use center::attach_file;
pub(crate) use embed::{boxed, shown_threads};
// A thread that starts as a chat holds its first message in the box, where the model, effort and
// mode chips are, instead of having it typed into a terminal.
pub(crate) fn seed(thread: &ThreadId, text: String, cx: &mut App) {
    draft::keep(thread, text, Vec::new(), cx);
}
pub(crate) const CONTEXT: &str = "Chat";
impl ComposerMenu {
    pub(super) fn is_mode(&self, id: &str) -> bool {
        matches!(self, Self::Mode(open) if open == id)
    }
}
// The waiting message the person is rewriting, with its own box and the Enter that saves it.
