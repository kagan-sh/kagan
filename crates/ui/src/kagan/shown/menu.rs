use gpui::{
    App, ElementId, Entity, InteractiveElement as _, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use kg_domain::{Thread, ThreadNotify};
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::h_flex;
use kg_kit::component::menu::{PopupMenu, PopupMenuItem};

use crate::kagan::actions::{ArchiveThread, CopyThreadId, MoveThread, RenameThread, TogglePinned};
use crate::kagan::controls::{MenuKey, bound_strokes, control, menu_item_with_keys};
use crate::kagan::shown::state::ThreadPick;
use crate::theme::TypeScale as _;
use crate::ui_registry::Facts;

const NOTIFY_CHOICES: [(ThreadNotify, &str, &str); 4] = [
    (ThreadNotify::Default, "thread-notify-default", "Default"),
    (ThreadNotify::All, "thread-notify-all", "All"),
    (
        ThreadNotify::Asks,
        "thread-notify-asks",
        "Only when it asks me",
    ),
    (ThreadNotify::Muted, "thread-notify-muted", "Muted"),
];

// The title bar and a sidebar row show the same menu. `head` adds the title bar's top rows and
// `tail` adds items after the notifications.
pub(in crate::kagan) fn thread_menu(
    thread: &Thread,
    on_pick: impl Fn(ThreadPick, &mut Window, &mut App) + Clone + 'static,
    tail: impl FnOnce(PopupMenu) -> PopupMenu + 'static,
    window: &mut Window,
    cx: &mut App,
) -> Entity<PopupMenu> {
    thread_menu_with_head(thread, on_pick, |menu, _| menu, tail, window, cx)
}

pub(super) fn thread_menu_with_head(
    thread: &Thread,
    on_pick: impl Fn(ThreadPick, &mut Window, &mut App) + Clone + 'static,
    head: impl FnOnce(PopupMenu, &mut App) -> PopupMenu + 'static,
    tail: impl FnOnce(PopupMenu) -> PopupMenu + 'static,
    window: &mut Window,
    cx: &mut App,
) -> Entity<PopupMenu> {
    let pin = if thread.pinned { "Unpin" } else { "Pin" };
    let notify = thread.notify;
    let max_height = window.viewport_size().height - px(2. * crate::design::fixed::PAGE_INSET);
    PopupMenu::build(window, cx, move |menu, _window, cx| {
        let height = crate::theme::row_height(cx);
        let gap = crate::theme::space(crate::theme::SpaceStep::Lg, cx);
        let no_key = MenuKey::new(&[], cx);
        let menu = menu.scrollable(true).max_h(max_height);
        let menu = head(menu, cx);
        let on_notify = on_pick.clone();
        let item = move |pick: ThreadPick, id: &'static str, label: &'static str, key: MenuKey| {
            let on_pick = on_pick.clone();
            PopupMenuItem::element(move |_, _| {
                menu_item_with_keys(id, label, key.clone(), height, gap, None)
            })
            .on_click(move |_, window, cx| on_pick(pick.clone(), window, cx))
        };
        let menu = menu
            .item(item(
                ThreadPick::Pin,
                "thread-pin",
                pin,
                MenuKey::new(&bound_strokes(&TogglePinned, cx), cx),
            ))
            .item(item(
                ThreadPick::Archive,
                "thread-archive",
                "Archive",
                MenuKey::new(&bound_strokes(&ArchiveThread, cx), cx),
            ))
            .item(item(
                ThreadPick::Rename,
                "thread-rename",
                "Rename…",
                MenuKey::new(&bound_strokes(&RenameThread, cx), cx),
            ))
            .item(item(
                ThreadPick::CopyId,
                "thread-copy-id",
                "Copy thread ID",
                MenuKey::new(&bound_strokes(&CopyThreadId, cx), cx),
            ))
            .separator()
            // One row, because the card it opens is the destination list: sixteen projects in a
            // menu is a scroll with no way to type a name.
            .item(item(
                ThreadPick::OpenMove,
                "thread-menu-move",
                "Move to project…",
                MenuKey::new(&bound_strokes(&MoveThread, cx), cx),
            ));
        // The title names the level in force, and the list keeps the check on that row.
        let level = NOTIFY_CHOICES
            .iter()
            .find(|(level, ..)| *level == notify)
            .map_or("Default", |(_, _, label)| label);
        let menu = menu_group(
            menu.separator(),
            "thread-menu-notify",
            &format!("Notifications · {level}"),
            height,
        );
        let menu = NOTIFY_CHOICES
            .into_iter()
            .fold(menu, |menu, (level, id, label)| {
                let on_pick = on_notify.clone();
                let key = no_key.clone();
                let on = level == notify;
                menu.item(
                    PopupMenuItem::element(move |_, _| {
                        menu_item_with_keys(id, label, key.clone(), height, gap, Some(on))
                    })
                    .on_click(move |_, window, cx| {
                        on_pick(ThreadPick::Notify(level), window, cx);
                    }),
                )
            });
        tail(menu)
            .separator()
            .item(item(
                ThreadPick::NewAutomation,
                "thread-new-automation",
                "New automation…",
                MenuKey::new(&[], cx),
            ))
            .item(item(
                ThreadPick::SaveDiagnostics,
                "save-diagnostics",
                "Save diagnostics",
                MenuKey::new(&[], cx),
            ))
    })
}

// A group's title row: it names the choices under it and the keyboard walks past it. Its text is
// cut to the menu's width, with the whole name in the tooltip, so a long title cannot run out of
// the card or the window.
pub(in crate::kagan) fn menu_group(
    menu: PopupMenu,
    id: &'static str,
    name: &str,
    height: f32,
) -> PopupMenu {
    let shown = SharedString::from(name);
    menu.item(
        PopupMenuItem::element(move |_, cx| {
            let tip = shown.clone();
            control(
                ElementId::Name(id.into()),
                Facts::label(shown.clone(), shown.clone()),
                h_flex()
                    .w_full()
                    .h(px(height))
                    .items_center()
                    .min_w_0()
                    .child(
                        div()
                            .id(ElementId::Name(format!("{id}-label").into()))
                            .max_w(px(crate::design::fixed::MENU_LABEL))
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .tooltip(move |window, cx| {
                                kg_kit::component::tooltip::Tooltip::new(tip.clone())
                                    .build(window, cx)
                            })
                            .type_caption(cx)
                            .text_color(cx.theme().muted_foreground)
                            .child(shown.clone()),
                    ),
            )
        })
        .disabled(true),
    )
}
