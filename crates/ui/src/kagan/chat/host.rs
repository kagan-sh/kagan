use super::menu::Menu;
use super::view::{ChatRequest, ChatView};
use crate::design::prose;
use gpui::{AnyElement, App, FocusHandle, IntoElement as _, SharedString, WeakEntity, Window};
#[cfg(feature = "desktop")]
use gpui::{ParentElement as _, Styled as _};
use kg_domain::{Role, ThreadId, Timestamp};
#[cfg(feature = "desktop")]
use kg_ui_shared::chat::host::MarkdownKind;
use kg_ui_shared::chat::host::{ChatHost, MarkdownView, MessageMenu};
use kg_ui_shared::chat::ids;
use kg_ui_shared::chat::part::model::{RowKey, Staged};
use std::path::PathBuf;
use std::rc::Rc;
#[derive(Clone)]
pub(super) struct ChatHostRef(pub(super) WeakEntity<ChatView>);
impl ChatHost for ChatHostRef {
    fn busy(&self, cx: &App) -> bool {
        self.0.read_with(cx, ChatView::busy).unwrap_or(false)
    }
    fn clock_now(&self, cx: &App) -> Timestamp {
        crate::HostClient::global(cx).clock_now(cx)
    }
    fn settling(&self, row: u64, cx: &App) -> bool {
        let at = cx.background_executor().now();
        self.0
            .read_with(cx, |this, _| this.transcript.settling(row, at))
            .unwrap_or(false)
    }
    fn editing_sent_seq(&self, cx: &App) -> Option<u64> {
        self.0
            .read_with(cx, |this, _| this.editing_sent_seq())
            .ok()
            .flatten()
    }
    fn message_focus(&self, row: u64, window: &mut Window, cx: &mut App) -> FocusHandle {
        let existing = self
            .0
            .read_with(cx, |this, _| this.message_focus.get(&row).cloned())
            .ok()
            .flatten();
        existing.unwrap_or_else(|| crate::design::tab_stop(window, cx, ids::named("message", row)))
    }
    fn who(&self, cx: &App) -> SharedString {
        self.0.read_with(cx, ChatView::who).unwrap_or_default()
    }
    fn member_choice(&self, key: RowKey, cx: &App) -> Option<bool> {
        self.0
            .read_with(cx, |this, _| this.transcript.member_choice(key))
            .ok()
            .flatten()
    }
    fn row_width(&self, cx: &App) -> Option<f32> {
        self.0
            .read_with(cx, |this, _| this.row_width)
            .ok()
            .flatten()
    }
    fn folder(&self, cx: &App) -> Option<PathBuf> {
        self.0.read_with(cx, ChatView::folder).ok().flatten()
    }
    fn toggle(&self, key: RowKey, cx: &mut App) {
        _ = self.0.update(cx, |this, cx| this.toggle(key, cx));
    }
    fn sent_editor(&self, row: u64, window: &mut Window, cx: &mut App) -> AnyElement {
        ChatView::draw_sent_editor(&self.0, row, window, cx)
    }
    fn message_menu(&self, row: u64, role: Role, text: SharedString, cx: &App) -> MessageMenu {
        let menu = self
            .0
            .read_with(cx, |this, cx| {
                Menu::of(this, &self.0, row, role, text.clone(), cx)
            })
            .unwrap_or_else(|_| Menu::none(self.0.clone(), row, text));
        let edit = menu.edit;
        let cont = menu.cont;
        MessageMenu {
            edit,
            cont,
            context: Rc::new(move |popup, window, cx| menu.clone().build(popup, window, cx)),
        }
    }
    fn edit_message(&self, seq: u64, window: &mut Window, cx: &mut App) {
        _ = self
            .0
            .update(cx, |this, cx| this.start_sent_here(seq, window, cx));
    }
    fn continue_message(&self, seq: u64, window: &mut Window, cx: &mut App) {
        _ = self
            .0
            .update(cx, |this, cx| this.continue_from(seq, window, cx));
    }
    fn sent_cards(&self, staged: &[&Staged], cx: &mut App) -> Option<AnyElement> {
        super::attach::sent(staged, cx)
    }
    fn markdown_view(&self, view: MarkdownView, cx: &App) -> AnyElement {
        let MarkdownView {
            id,
            text,
            row,
            order,
            blocks,
            kind,
        } = view;
        let view = prose::view(id.clone(), text, order, blocks, cx);
        #[cfg(feature = "desktop")]
        {
            let view = crate::kagan::browser::links::chat_links(view, &self.0);
            if kind == MarkdownKind::Thought {
                return view.into_any_element();
            }
            let column = match blocks {
                prose::Blocks::Box => return view.into_any_element(),
                prose::Blocks::Column(width) => width,
            };
            let thread = self
                .0
                .read_with(cx, |this, _| this.thread.clone())
                .unwrap_or_else(|_| ThreadId(String::new()));
            let parser_revision = {
                use std::hash::{Hash as _, Hasher as _};
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                thread.0.hash(&mut hasher);
                id.hash(&mut hasher);
                hasher.finish()
            };
            view.markdown_parser_revision(parser_revision)
                .markdown_block_parser(move |node, parse| {
                    super::prototype::claim(node, parse, &thread, row)
                })
                .markdown_block_renderer(super::prototype::NAME, move |node, window, cx| {
                    gpui::div()
                        .w(gpui::px(column))
                        .child(super::prototype::draw(node, window, cx))
                })
                .into_any_element()
        }
        #[cfg(not(feature = "desktop"))]
        {
            let _ = (id, kind, row, self);
            view.into_any_element()
        }
    }
    fn more(&self, row: u64, cx: &App) -> bool {
        self.0
            .read_with(cx, |this, _| this.more.contains(&row))
            .unwrap_or(false)
    }
    fn toggle_more(&self, row: u64, cx: &mut App) {
        _ = self.0.update(cx, |this, cx| this.toggle_more(row, cx));
    }
    fn review(&self, path: String, cx: &mut App) {
        _ = self
            .0
            .update(cx, |_, cx| cx.emit(ChatRequest::Review(path)));
    }
    fn open_skill(&self, cx: &mut App) {
        crate::kagan::show_skills(cx).detach();
    }
    fn thread_ref(&self, thread: &ThreadId, cx: &App) -> Option<(String, bool)> {
        super::refs::resolve(thread, cx)
    }
    fn select_thread(&self, thread: ThreadId, cx: &mut App) {
        _ = self
            .0
            .update(cx, |_, cx| cx.emit(ChatRequest::Select(thread)));
    }
}
