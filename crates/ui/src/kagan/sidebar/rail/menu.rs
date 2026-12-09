//! A plugin's icon menu: the one action that hides it from the row.

use super::Sidebar;
use crate::kagan::controls::control;
use crate::kagan::plugin_actions::set_rail;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::{
    Anchor, Context, DismissEvent, Entity, FocusHandle, Focusable as _, InteractiveElement as _,
    IntoElement, ParentElement as _, Role, StatefulInteractiveElement as _, Styled as _, Window,
    anchored, deferred, div,
};
use kg_domain::{PluginId, RailAction};

impl Sidebar {
    // The keyboard's menu. It opens over the icon, takes focus, and returns focus to the icon when
    // closed, unless the item hid the icon, in which case focus stays on the list.
    pub(super) fn open_rail_menu(
        &mut self,
        row: String,
        plugin: &PluginId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.rail_menu.is_some() {
            return;
        }
        let list = self.focus.clone();
        let menu = PopupMenu::build(window, cx, |menu, _, _| rail_menu(menu, plugin, &list));
        let icon = self.row_focus.get(&row).cloned();
        let dismiss = cx.subscribe_in(
            &menu,
            window,
            move |this, menu, _: &DismissEvent, window, cx| {
                this.rail_menu = None;
                let kept = menu.read(cx).focus_handle(cx).contains_focused(window, cx);
                if let Some(icon) = icon
                    .as_ref()
                    .filter(|_| kept || window.focused(cx).is_none())
                {
                    window.focus(icon, cx);
                }
                cx.notify();
            },
        );
        menu.read(cx).focus_handle(cx).focus(window, cx);
        self.rail_menu = Some((menu, dismiss, row));
        cx.notify();
    }
}

// One item builder for both the pointer's and the keyboard's menu. Hiding moves focus to the list
// first, because the icon leaves.
pub(super) fn rail_menu(menu: PopupMenu, plugin: &PluginId, list: &FocusHandle) -> PopupMenu {
    let (plugin, list) = (plugin.clone(), list.clone());
    menu.item(
        PopupMenuItem::element(|_, _| {
            div()
                .id("rail-hide")
                .ui_observe_as(Facts {
                    role: Role::MenuItem,
                    ..Facts::button("Hide from rail")
                })
                .child("Hide from rail")
        })
        .on_click(move |_, window, cx| {
            window.focus(&list, cx);
            set_rail(plugin.clone(), RailAction::Hide, cx);
        }),
    )
}

pub(super) fn popup(menu: Entity<PopupMenu>) -> impl IntoElement {
    div().absolute().top_0().right_0().size_0().child(deferred(
        anchored().anchor(Anchor::TopLeft).child(
            div()
                .id("rail-menu-layer")
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(control(
                    "rail-menu-popup",
                    Facts {
                        role: Role::Menu,
                        ..Facts::button("Rail icon")
                    },
                    menu,
                )),
        ),
    ))
}
