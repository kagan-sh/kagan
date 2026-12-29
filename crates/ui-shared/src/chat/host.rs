use super::part::model::{RowKey, Staged};
use crate::design::prose;
use gpui::{AnyElement, App, FocusHandle, SharedString, Window};
use kg_domain::{Role, ThreadId, Timestamp};
use kg_kit::component::menu::PopupMenu;
use std::path::PathBuf;
use std::rc::Rc;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkdownKind {
    Message,
    Thought,
}
pub type MenuContext = Rc<dyn Fn(PopupMenu, &mut Window, &mut App) -> PopupMenu>;

pub struct MessageMenu {
    pub edit: bool,
    pub cont: bool,
    pub context: MenuContext,
}

pub struct MarkdownView {
    pub id: String,
    pub text: SharedString,
    pub row: u64,
    pub order: u64,
    pub blocks: prose::Blocks,
    pub kind: MarkdownKind,
}
pub trait ChatHost: Clone + 'static {
    fn busy(&self, cx: &App) -> bool;
    fn clock_now(&self, cx: &App) -> Timestamp;
    fn settling(&self, row: u64, cx: &App) -> bool;
    fn editing_sent_seq(&self, cx: &App) -> Option<u64>;
    fn message_focus(&self, row: u64, window: &mut Window, cx: &mut App) -> FocusHandle;
    fn who(&self, cx: &App) -> SharedString;
    fn member_choice(&self, key: RowKey, cx: &App) -> Option<bool>;
    fn row_width(&self, cx: &App) -> Option<f32>;
    fn folder(&self, cx: &App) -> Option<PathBuf>;
    fn toggle(&self, key: RowKey, cx: &mut App);
    fn sent_editor(&self, row: u64, window: &mut Window, cx: &mut App) -> AnyElement;
    fn message_menu(&self, row: u64, role: Role, text: SharedString, cx: &App) -> MessageMenu;
    fn edit_message(&self, seq: u64, window: &mut Window, cx: &mut App);
    fn continue_message(&self, seq: u64, window: &mut Window, cx: &mut App);
    fn sent_cards(&self, staged: &[&Staged], cx: &mut App) -> Option<AnyElement>;
    fn markdown_view(&self, view: MarkdownView, cx: &App) -> AnyElement;
    fn more(&self, row: u64, cx: &App) -> bool;
    fn toggle_more(&self, row: u64, cx: &mut App);
    fn review(&self, path: String, cx: &mut App);
    fn open_skill(&self, cx: &mut App);
    fn thread_ref(&self, thread: &ThreadId, cx: &App) -> Option<(String, bool)>;
    fn select_thread(&self, thread: ThreadId, cx: &mut App);
}
