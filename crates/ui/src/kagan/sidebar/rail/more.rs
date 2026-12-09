//! The More icon at the foot's end, and the menu of the icons the row has no room for.

use super::{RailIcon, Sidebar};
use crate::kagan::controls::menu_popup_above;
use crate::theme::{SpaceStep, radius, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::{Icon, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, DismissEvent, ElementId, Entity, FocusHandle, Focusable as _,
    InteractiveElement as _, IntoElement, ParentElement as _, Role, Styled as _, Subscription,
    Window, div, px,
};

#[derive(Default)]
struct MoreState {
    menu: Option<(Entity<PopupMenu>, Subscription)>,
}

impl MoreState {
    fn open(&self) -> Option<Entity<PopupMenu>> {
        self.menu.as_ref().map(|(menu, _)| menu.clone())
    }
}

fn state(window: &mut Window, cx: &mut Context<Sidebar>) -> Entity<MoreState> {
    window.use_keyed_state(ElementId::Name("rail-more-menu".into()), cx, |_, _| {
        MoreState::default()
    })
}

// One menu at the row's end, listing the icons the row has no room for, each with its name, its
// own mark and the same action its rail icon runs. It opens over the row, takes the keyboard, and
// gives it back to the More icon when it closes.
pub(super) fn more(
    hidden: &[RailIcon],
    window: &mut Window,
    cx: &mut Context<Sidebar>,
) -> AnyElement {
    let state = state(window, cx);
    let focus = crate::kagan::tab_stop(window, cx, "rail-more-focus");
    let clicked = focus.clone();
    let pressed = hidden.to_vec();
    let pressed_state = state.clone();
    let activate = hidden.to_vec();
    let activate_focus = focus.clone();
    let activate_state = state.clone();
    let enter = hidden.to_vec();
    let enter_focus = focus.clone();
    let enter_state = state.clone();
    let open = state.read(cx).open();
    div()
        .id("rail-more")
        .flex_shrink_0()
        .key_context("SidebarRow")
        .track_focus(&focus)
        .ui_observe_as(Facts {
            focus: Some(focus.clone()),
            ..Facts::button("More icons")
        })
        .on_action(cx.listener(move |_, _: &super::ActivateRow, window, cx| {
            open_more(
                &activate_state,
                activate.clone(),
                &activate_focus,
                window,
                cx,
            );
        }))
        .on_action(cx.listener(move |_, _: &super::EnterRow, window, cx| {
            open_more(&enter_state, enter.clone(), &enter_focus, window, cx);
        }))
        .child(
            crate::design::IconButton::new("rail-more-button", MoreState::icon(), "More icons")
                .tooltip("More icons")
                .rounded(radius(cx))
                .tab_stop(false)
                .on_click(cx.listener(move |_, _, window, cx| {
                    window.focus(&clicked, cx);
                    open_more(&pressed_state, pressed.clone(), &clicked, window, cx);
                })),
        )
        .when_some(open, |row, menu| {
            row.child(menu_popup_above(
                &menu,
                "rail-more-layer",
                "rail-more-menu",
                "More icons",
            ))
        })
        .into_any_element()
}

impl MoreState {
    fn icon() -> Icon {
        Icon::new(gpui_kit::assets::IconName::Ellipsis)
    }
}

fn open_more(
    state: &Entity<MoreState>,
    hidden: Vec<RailIcon>,
    focus: &FocusHandle,
    window: &mut Window,
    cx: &mut Context<Sidebar>,
) {
    if state.read(cx).menu.is_some() {
        return;
    }
    let sidebar = cx.entity().downgrade();
    let menu = PopupMenu::build(window, cx, move |menu, window, cx| {
        more_menu(menu, hidden.clone(), &sidebar, window, cx)
    });
    let focus = focus.clone();
    let own_state = state.clone();
    let dismiss = cx.subscribe_in(
        &menu,
        window,
        move |_, menu, _: &DismissEvent, window, cx| {
            own_state.update(cx, |state, _| state.menu = None);
            let kept = menu.read(cx).focus_handle(cx).contains_focused(window, cx);
            if kept || window.focused(cx).is_none() {
                window.focus(&focus, cx);
            }
            cx.notify();
        },
    );
    menu.read(cx).focus_handle(cx).focus(window, cx);
    state.update(cx, |state, _| state.menu = Some((menu, dismiss)));
    cx.notify();
}

fn more_menu(
    menu: PopupMenu,
    icons: Vec<RailIcon>,
    sidebar: &gpui_kit::WeakEntity<Sidebar>,
    _: &mut Window,
    _: &mut Context<PopupMenu>,
) -> PopupMenu {
    icons.into_iter().fold(menu, |menu, icon| {
        let open = icon.open.clone();
        let sidebar = sidebar.clone();
        let title = icon.title.clone();
        let mark = icon.mark.clone();
        let id = format!("rail-more-{}", icon.id);
        menu.item(
            PopupMenuItem::element(move |_, cx| {
                crate::kagan::controls::control(
                    ElementId::Name(id.clone().into()),
                    Facts {
                        role: Role::MenuItem,
                        ..Facts::button(title.clone())
                    },
                    h_flex()
                        .w_full()
                        .items_center()
                        .gap(px(space(SpaceStep::Sm, cx)))
                        .child(mark.element(cx))
                        .child(title.clone()),
                )
            })
            .on_click(move |_, _, cx| {
                _ = sidebar.update(cx, |_, cx| open.run(cx));
            }),
        )
    })
}
