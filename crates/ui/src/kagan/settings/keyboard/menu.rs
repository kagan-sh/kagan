use gpui::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    WeakEntity, div,
};
use kg_kit::component::menu::{PopupMenu, PopupMenuItem};
use kg_kit::icons::IconName;

use crate::design;
use crate::kagan::controls::control;
use crate::kagan::settings::Kagan;
use crate::kagan::settings::keyboard::shortcut::Save;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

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
        design::IconButton::new(
            format!("{id}-button"),
            IconName::Ellipsis,
            "Shortcut actions",
        )
        .tooltip(tip)
        .skip_tab()
        .menu(move |menu, _, _| opened.build(menu)),
    )
    .into_any_element()
}
