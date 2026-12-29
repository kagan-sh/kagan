use crate::kagan::controls::{control, menu_popup};
use crate::kagan::dispatch;
use crate::kagan::shown::menu_group;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    Context, DismissEvent, Focusable as _, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, Styled as _, Window, div,
};
use kg_domain::{Op, PreferenceOp};
use kg_kit::component::menu::{PopupMenu, PopupMenuItem};
use serde_json::{Value, json};

use crate::kagan::sidebar::state::{ActivateRow, EnterRow, Sidebar};
use kg_ui_shared::thread_list::ThreadOrder;

impl Sidebar {
    fn open_list_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.list_menu.is_some() {
            return;
        }
        let options = self.options;
        let height = crate::theme::row_height(cx);
        let menu = PopupMenu::build(window, cx, |menu, _, _| {
            let menu = menu_group(menu, "sidebar-list-order", "Order", height)
                .item(choice(
                    "sidebar-order-current",
                    "Current order",
                    options.order == ThreadOrder::Current,
                    set(
                        kg_domain::prefs::SIDEBAR_ORDER,
                        json!(kg_domain::prefs::SIDEBAR_ORDER_CURRENT),
                    ),
                ))
                .item(choice(
                    "sidebar-order-attention",
                    "Attention, newest first",
                    options.order == ThreadOrder::Attention,
                    set(
                        kg_domain::prefs::SIDEBAR_ORDER,
                        json!(kg_domain::prefs::SIDEBAR_ORDER_ATTENTION),
                    ),
                ))
                .item(choice(
                    "sidebar-unread-first",
                    "Unread first",
                    options.unread_first,
                    set(
                        kg_domain::prefs::SIDEBAR_UNREAD_FIRST,
                        json!(!options.unread_first),
                    ),
                ));
            menu_group(menu, "sidebar-list-projects", "Projects", height).item(choice(
                "sidebar-hide-empty-projects",
                "Hide empty projects",
                options.hide_empty_projects,
                set(
                    kg_domain::prefs::SIDEBAR_HIDE_EMPTY_PROJECTS,
                    json!(!options.hide_empty_projects),
                ),
            ))
        });
        let dismiss = cx.subscribe_in(&menu, window, |this, menu, _: &DismissEvent, window, cx| {
            this.list_menu = None;
            let kept = menu.read(cx).focus_handle(cx).contains_focused(window, cx);
            if kept || window.focused(cx).is_none() {
                window.focus(&this.list_focus, cx);
            }
            cx.notify();
        });
        menu.read(cx).focus_handle(cx).focus(window, cx);
        self.list_menu = Some((menu, dismiss));
        cx.notify();
    }
}

fn set(key: &'static str, value: Value) -> Op {
    Op::Preference(PreferenceOp::Set {
        key: key.into(),
        value,
    })
}

fn choice(id: &'static str, label: &'static str, on: bool, op: Op) -> PopupMenuItem {
    PopupMenuItem::element(move |_, _| {
        control(
            id,
            Facts {
                role: Role::MenuItem,
                selected: Some(on),
                ..Facts::button(label)
            },
            label,
        )
    })
    .checked(on)
    .on_click(move |_, _, cx| {
        dispatch::logged(op.clone(), cx);
    })
}

pub(super) fn button(sidebar: &Sidebar, cx: &mut Context<Sidebar>) -> impl IntoElement {
    let focus = sidebar.list_focus.clone();
    let menu = sidebar.list_menu.as_ref().map(|(menu, _)| menu.clone());
    div()
        .id("sidebar-list-options")
        .relative()
        .flex_shrink_0()
        .key_context("SidebarRow")
        .track_focus(&focus)
        .ui_observe_as(Facts {
            focus: Some(focus.clone()),
            selected: Some(menu.is_some()),
            ..Facts::button("List options")
        })
        .on_action(cx.listener(|this, _: &ActivateRow, window, cx| {
            this.open_list_menu(window, cx);
        }))
        .on_action(cx.listener(|this, _: &EnterRow, window, cx| {
            this.open_list_menu(window, cx);
        }))
        .child(
            crate::design::IconButton::new(
                "sidebar-list-options-button",
                kg_kit::icons::IconName::ListSortAscending,
                "List options",
            )
            .skip_tab()
            .when(menu.is_some(), crate::design::IconButton::selected)
            .on_click(cx.listener(|this, _, window, cx| this.open_list_menu(window, cx))),
        )
        .when_some(menu, |button, menu| {
            button.child(menu_popup(
                &menu,
                "sidebar-list-layer",
                "sidebar-list-menu",
                "List options",
            ))
        })
}
