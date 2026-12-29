use std::rc::Rc;

use gpui::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, px,
};
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::{h_flex, v_flex};

use crate::theme::{SpaceStep, TypeScale as _, fixed, radius, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SoftKey {
    Esc,
    Tab,
    Ctrl,
    Up,
    Down,
    Left,
    Right,
}

impl SoftKey {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Esc => "Esc",
            Self::Tab => "Tab",
            Self::Ctrl => "Ctrl",
            Self::Up => "↑",
            Self::Down => "↓",
            Self::Left => "←",
            Self::Right => "→",
        }
    }

    #[must_use]
    pub fn bytes(self, ctrl: bool, app_cursor: bool) -> Option<String> {
        let arrow = |final_byte: char| {
            if ctrl {
                format!("\x1b[1;5{final_byte}")
            } else if app_cursor {
                format!("\x1bO{final_byte}")
            } else {
                format!("\x1b[{final_byte}")
            }
        };
        match self {
            Self::Esc => Some("\x1b".into()),
            Self::Tab => Some("\t".into()),
            Self::Ctrl => None,
            Self::Up => Some(arrow('A')),
            Self::Down => Some(arrow('B')),
            Self::Right => Some(arrow('C')),
            Self::Left => Some(arrow('D')),
        }
    }

    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::Esc => "soft-key-esc",
            Self::Tab => "soft-key-tab",
            Self::Ctrl => "soft-key-ctrl",
            Self::Up => "soft-key-up",
            Self::Down => "soft-key-down",
            Self::Left => "soft-key-left",
            Self::Right => "soft-key-right",
        }
    }
}

type Press = Rc<dyn Fn(SoftKey, &mut App)>;

fn key(key: SoftKey, ctrl: bool, press: &Press, cx: &App) -> AnyElement {
    let selected = key == SoftKey::Ctrl && ctrl;
    let label = key.label();
    let fire = Rc::clone(press);
    div()
        .id(ElementId::Name(SharedString::from(key.id())))
        .ui_observe_as(Facts {
            selected: Some(selected),
            ..Facts::button(label)
        })
        .aria_label(label)
        .h(px(fixed::KEY_ROW))
        .min_w(px(fixed::KEY_ROW))
        .px(px(space(SpaceStep::Sm, cx)))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(radius(cx)))
        .border_1()
        .border_color(if selected {
            cx.theme().ring
        } else {
            cx.theme().border
        })
        .bg(if selected {
            cx.theme().sidebar_accent
        } else {
            cx.theme().muted
        })
        .type_caption(cx)
        .text_color(cx.theme().foreground)
        .on_click(move |_, _, cx| fire(key, cx))
        .child(label)
        .into_any_element()
}

fn row(keys: &[SoftKey], ctrl: bool, press: &Press, cx: &App) -> AnyElement {
    h_flex()
        .items_center()
        .gap(px(space(SpaceStep::Xs, cx)))
        .children(keys.iter().map(|key| self::key(*key, ctrl, press, cx)))
        .into_any_element()
}

pub fn soft_keybar(
    ctrl: bool,
    on_key: impl Fn(SoftKey, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let press: Press = Rc::new(on_key);
    v_flex()
        .id("soft-keybar")
        .ui_container()
        .w_full()
        .flex_shrink_0()
        .gap(px(space(SpaceStep::Xs, cx)))
        .px(px(space(SpaceStep::Sm, cx)))
        .py(px(space(SpaceStep::Xs, cx)))
        .bg(cx.theme().background)
        .border_t_1()
        .border_color(cx.theme().border)
        .child(row(
            &[SoftKey::Esc, SoftKey::Tab, SoftKey::Ctrl],
            ctrl,
            &press,
            cx,
        ))
        .child(row(
            &[SoftKey::Left, SoftKey::Up, SoftKey::Down, SoftKey::Right],
            ctrl,
            &press,
            cx,
        ))
        .into_any_element()
}

#[cfg(test)]
#[path = "soft_keys_test.rs"]
mod tests;
