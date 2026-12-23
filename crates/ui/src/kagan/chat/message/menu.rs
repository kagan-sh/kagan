use crate::design::{SpaceStep, space};
use crate::kagan::actions::{ContinueInNewThread, EditMessage};
use crate::kagan::chat::view::ChatView;
use crate::kagan::controls::{MenuKey, bound_strokes, menu_item_with_keys};
use gpui::{App, ClipboardItem, SharedString, WeakEntity, Window};
use kg_domain::Role;
use kg_kit::component::menu::{PopupMenu, PopupMenuItem};

#[derive(Clone)]
pub(in crate::kagan::chat) struct Menu {
    pub(super) chat: WeakEntity<ChatView>,
    pub(super) seq: u64,
    pub(super) text: SharedString,
    pub(super) edit: bool,
    pub(super) cont: bool,
}

impl Menu {
    pub(in crate::kagan::chat) fn of(
        this: &ChatView,
        chat: &WeakEntity<ChatView>,
        seq: u64,
        role: Role,
        text: SharedString,
        cx: &App,
    ) -> Self {
        Self {
            chat: chat.clone(),
            seq,
            text,
            edit: this.can_edit(seq, role, cx),
            cont: role == Role::Agent && this.can_continue_here(seq, cx),
        }
    }

    pub(in crate::kagan::chat) fn none(
        chat: WeakEntity<ChatView>,
        seq: u64,
        text: SharedString,
    ) -> Self {
        Self {
            chat,
            seq,
            text,
            edit: false,
            cont: false,
        }
    }

    pub(super) fn build(self, menu: PopupMenu, _window: &mut Window, cx: &mut App) -> PopupMenu {
        let height = crate::theme::row_height(cx);
        let gap = space(SpaceStep::Lg, cx);
        let copy_id = format!("chat-message-{}-copy", self.seq);
        let copy_key = MenuKey::new(&[], cx);
        let copied = self.text.clone();
        let menu = menu.item(
            PopupMenuItem::element(move |_, _| {
                menu_item_with_keys(copy_id.clone(), "Copy", copy_key.clone(), height, gap, None)
            })
            .on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(copied.to_string()));
            }),
        );
        let menu = if self.edit {
            let id = format!("chat-message-{}-edit", self.seq);
            let chat = self.chat.clone();
            let seq = self.seq;
            let key = MenuKey::new(&bound_strokes(&EditMessage, cx), cx);
            menu.item(
                PopupMenuItem::element(move |_, _| {
                    menu_item_with_keys(
                        id.clone(),
                        "Edit and rerun…",
                        key.clone(),
                        height,
                        gap,
                        None,
                    )
                })
                .on_click(move |_, window, cx| {
                    _ = chat.update(cx, |this, cx| this.start_sent_here(seq, window, cx));
                }),
            )
        } else {
            menu
        };
        if self.cont {
            let id = format!("chat-message-{}-continue", self.seq);
            let chat = self.chat.clone();
            let seq = self.seq;
            let key = MenuKey::new(&bound_strokes(&ContinueInNewThread, cx), cx);
            menu.item(
                PopupMenuItem::element(move |_, _| {
                    menu_item_with_keys(
                        id.clone(),
                        "Continue in a new thread",
                        key.clone(),
                        height,
                        gap,
                        None,
                    )
                })
                .on_click(move |_, window, cx| {
                    _ = chat.update(cx, |this, cx| this.continue_from(seq, window, cx));
                }),
            )
        } else {
            menu
        }
    }
}
