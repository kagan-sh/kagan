use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    WeakEntity, div,
};

use super::super::Kagan;
use super::Save;
use crate::kagan::controls::control;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

/// A row's menu, opened by its `…` or by Shift+F10 on its keys.
#[derive(Clone)]
pub(super) struct RowMenu {
    pub(super) id: String,
    pub(super) action: String,
    pub(super) reset: bool,
    pub(super) remove: bool,
    pub(super) kagan: WeakEntity<Kagan>,
}

impl RowMenu {
    pub(super) fn build(&self, menu: PopupMenu) -> PopupMenu {
        let mut menu = menu;
        if self.reset {
            let action = self.action.clone();
            let kagan = self.kagan.clone();
            menu = menu.item(item(
                format!("shortcut-{}-reset", self.id),
                "Reset to default",
                move |cx| _ = kagan.update(cx, |this, cx| this.reset_shortcut(action.clone(), cx)),
            ));
        }
        if self.remove {
            let action = self.action.clone();
            let kagan = self.kagan.clone();
            menu = menu.item(item(
                format!("shortcut-{}-remove", self.id),
                "Remove",
                move |cx| {
                    _ = kagan.update(cx, |this, cx| {
                        this.save_shortcut(action.clone(), Save::Remove, cx);
                    });
                },
            ));
        }
        menu
    }
}

fn item(id: String, label: &'static str, act: impl Fn(&mut App) + 'static) -> PopupMenuItem {
    PopupMenuItem::element(move |_, _| {
        div()
            .id(ElementId::Name(id.clone().into()))
            .ui_observe_as(Facts {
                role: Role::MenuItem,
                ..Facts::button(label)
            })
            .child(label)
    })
    .on_click(move |_, _, cx| act(cx))
}

pub(super) fn menu_button(menu: &RowMenu) -> AnyElement {
    let id = format!("shortcut-{}-menu", menu.id);
    let opened = menu.clone();
    let tip = match (menu.reset, menu.remove) {
        (true, true) => "Reset this key to the default, or remove it",
        (true, false) => "Reset this key to the default",
        (false, _) => "Remove this key",
    };
    control(
        id.clone(),
        Facts {
            focus: None,
            ..Facts::button("Shortcut actions")
        },
        Button::new(ElementId::Name(format!("{id}-button").into()))
            .small()
            .ghost()
            .icon(IconName::Ellipsis)
            .accessibility_label("Shortcut actions")
            .tooltip(tip)
            .tab_stop(false)
            .dropdown_menu(move |menu, _, _| opened.build(menu)),
    )
    .into_any_element()
}
