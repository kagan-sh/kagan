use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, IconName, Selectable as _, Sizable as _, h_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use kg_core::Workspace;
use kg_domain::{Op, SurfaceOp};

use crate::theme::{SpaceStep, radius_md, space};

use super::tabs::{self, CloseTab};
use super::{ActivatePanelHeader, BUILT_IN, Fill, Tab, plugin_body};
use crate::kagan::controls::{control, menu_popup, text_width};
use crate::kagan::screen;
use crate::kagan::surface::{Slot, body_id, fills};
use crate::kagan::{Kagan, tab_stop};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;
pub(super) fn tab_body(
    kagan: &mut Kagan,
    tab: &Tab,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> Option<AnyElement> {
    let id = tab.id();
    let body = match tab {
        Tab::Questions => Some(kagan.render_needs(window, cx).into_any_element()),
        Tab::Changes => Some(kagan.render_changes(window, cx).into_any_element()),
        Tab::Details => Some(kagan.render_details(cx)),
        Tab::Browser => return Some(kagan.render_browser(cx)),
        Tab::Terminal(number) => {
            let view = kagan.tabs.view(*number)?.clone();
            return Some(div().size_full().child(view).into_any_element());
        }
        Tab::Preview => return Some(kagan.tabs.preview.as_ref()?.render(window, cx)),
        Tab::Plugin(_) => None,
    };
    if let Some(body) = body {
        return Some(
            div()
                .id(ElementId::Name(body_id(&id).into()))
                .ui_container()
                .p(px(space(SpaceStep::Md, cx)))
                .child(body)
                .into_any_element(),
        );
    }
    let slot = kagan.right.slots.iter().find(|slot| slot.id == id)?;
    let page = fills(slot, cx);
    Some(
        div()
            .id(ElementId::Name(body_id(&slot.id).into()))
            .ui_container()
            .size_full()
            .when(!page, gpui_kit::Styled::p_3)
            .when(page, gpui_kit::Styled::overflow_hidden)
            .track_focus(&slot.focus)
            .child(plugin_body(slot, true, window, cx))
            .into_any_element(),
    )
}

pub(super) fn tab_bar(
    kagan: &mut Kagan,
    selected: Option<&Tab>,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> AnyElement {
    let mut tabs: Vec<(Tab, AnyElement, f32)> = Vec::new();
    for (tab, title) in BUILT_IN {
        if tab.available(kagan, cx) {
            let width = tab_width(title, &tab, window, cx);
            tabs.push((
                tab.clone(),
                built_in_tab(kagan, &tab, title, selected, window, cx),
                width,
            ));
        }
    }
    for slot in &kagan.right.slots {
        let width = tab_width(&slot.title, &Tab::Plugin(slot.id.clone()), window, cx);
        tabs.push((
            Tab::Plugin(slot.id.clone()),
            plugin_tab(slot, selected, cx),
            width,
        ));
    }
    if kagan.thread_visible(cx) {
        for (tab, title, drawn) in kagan.right_tabs(selected, cx) {
            let width = tab_width(&title, &tab, window, cx);
            tabs.push((tab, drawn, width));
        }
    }
    // A tab that does not fit goes whole into the `»` list; the row never shows half a label.
    let widths: Vec<f32> = tabs.iter().map(|(_, _, width)| *width).collect();
    let chosen = selected.and_then(|selected| tabs.iter().position(|(tab, _, _)| tab == selected));
    let drawn = run(&widths, room(kagan, window, cx), chosen, cx);
    h_flex()
        .id("right-tab-bar")
        .ui_container()
        .flex_none()
        .w_full()
        .min_w_0()
        .h_9()
        .gap(px(space(SpaceStep::Sm, cx)))
        .px(px(space(SpaceStep::Sm, cx)))
        .border_b_1()
        .border_color(cx.theme().border)
        .child(
            h_flex()
                .id("right-tabs")
                .ui_container()
                .role(Role::TabList)
                .min_w_0()
                .flex_1()
                .overflow_hidden()
                .gap(px(space(SpaceStep::Xs, cx)))
                .children(
                    tabs.into_iter()
                        .skip(drawn.start)
                        .take(drawn.len())
                        .map(|(_, tab, _)| tab),
                ),
        )
        .child(overflow_button(kagan, cx))
        .child(plus_button(kagan, cx))
        .when(kagan.panes.right, |bar| {
            bar.child(full_button(kagan, window, cx))
        })
        .into_any_element()
}

// A small labelled button is 8 points either side of its label, and a close is a 20-point icon.
const TAB_PAD: f32 = 16.;
const TAB_CLOSE: f32 = 20.;
// A few points of slack per tab, so a measured label never paints past its share.
const TAB_SLACK: f32 = 4.;
// The `»`, `+` and full-screen buttons are 24-point icon buttons.
const BAR_BUTTON: f32 = 24.;
// The rail at the left edge is 48 points wide.
const RAIL: f32 = 48.;

fn tab_width(title: &str, tab: &Tab, window: &mut Window, cx: &App) -> f32 {
    let family = cx.theme().font_family.clone();
    // A small button paints its label at the kit's `text_sm`, 0.875 of the theme's font size.
    let size = f32::from(cx.theme().font_size) * 0.875;
    let label = text_width(title, &family, size, FontWeight::NORMAL, window);
    label + TAB_PAD + if tab.closes() { TAB_CLOSE } else { 0. } + TAB_SLACK
}

// The points the tabs get: the panel's drawn width, less the bar's 8-point side padding and each
// button with the 8-point gap before it.
fn tab_room(pane: f32, buttons: u8, gap: f32) -> f32 {
    pane - gap * 2. - f32::from(buttons) * (BAR_BUTTON + gap)
}

// The room the tabs have, taken from the width the panel is drawn at.
fn room(kagan: &Kagan, window: &mut Window, cx: &App) -> f32 {
    let pane = if kagan.screen.drawn(screen::Side::Right) && !kagan.panes.right {
        super::WIDTH
    } else if kagan.right.fill == Fill::Window && kagan.panes.right {
        f32::from(window.viewport_size().width) - RAIL
    } else {
        f32::from(kagan.right_fit(kagan.panes.left))
    };
    let buttons = if kagan.panes.right { 3 } else { 2 };
    tab_room(pane, buttons, space(SpaceStep::Sm, cx))
}

// The run of whole tabs the row draws. The chosen tab is always in it, and the tabs before and
// after it that do not fit stay in the `»` list.
fn run(widths: &[f32], room: f32, chosen: Option<usize>, cx: &App) -> std::ops::Range<usize> {
    let gap = space(SpaceStep::Xs, cx);
    let span = |start: usize, end: usize| {
        widths[start..=end]
            .iter()
            .enumerate()
            .map(|(step, width)| if step == 0 { *width } else { *width + gap })
            .sum::<f32>()
    };
    let mut start = 0;
    if let Some(chosen) = chosen {
        while start < chosen && span(start, chosen) > room {
            start += 1;
        }
    }
    let mut end = start;
    let mut used = 0.;
    while end < widths.len() {
        let next = if end == start {
            widths[end]
        } else {
            used + gap + widths[end]
        };
        if next > room {
            break;
        }
        used = next;
        end += 1;
    }
    start..end.max(start + usize::from(start < widths.len()))
}

fn full_button(kagan: &Kagan, window: &mut Window, cx: &mut Context<Kagan>) -> impl IntoElement {
    let (icon, label) = match kagan.right.fill {
        Fill::Column => (IconName::Maximize, "Full screen"),
        Fill::Window => (IconName::Minimize, "Exit full screen"),
    };
    let focus = tab_stop(window, cx, "right-full-focus");
    super::super::controls::reported(
        "right-full",
        Facts {
            selected: Some(kagan.right.fill == Fill::Window),
            focus: Some(focus.clone()),
            ..Facts::button(label)
        },
        Button::new("right-full-button")
            .small()
            .ghost()
            .icon(icon)
            .accessibility_label(label)
            .tooltip(label)
            .track_focus(&focus)
            .on_click(cx.listener(|this, _, _, cx| this.toggle_fill(cx))),
    )
}

fn built_in_tab(
    kagan: &mut Kagan,
    tab: &Tab,
    title: &str,
    selected: Option<&Tab>,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> AnyElement {
    let id = tab.id().into_owned();
    let focus = tab_stop(window, cx, ElementId::Name(super::header_focus(&id).into()));
    kagan.right.headers.insert(id.clone(), focus.clone());
    let active = selected == Some(tab);
    let header = format!("{id}-header");
    let take = focus.clone();
    let select = tab.clone();
    let tab = tabs::tab(
        header,
        title.to_owned().into(),
        active,
        move |this, window, cx| {
            window.focus(&take, cx);
            this.select_right_tab(select.clone(), cx);
        },
        None,
        Some(focus),
        cx,
    );
    div()
        .id(ElementId::Name(id.into()))
        .ui_container()
        .flex_none()
        .child(tab)
        .into_any_element()
}

fn plugin_tab(slot: &Slot, selected: Option<&Tab>, cx: &mut Context<Kagan>) -> AnyElement {
    let (plugin, id) = (slot.plugin.clone(), slot.contribution.clone());
    let close: CloseTab = (
        format!("right-tab-close-{}", slot.id).into(),
        Box::new(move |_, _, cx| {
            Workspace::dispatch(
                Op::Surface(SurfaceOp::Close {
                    plugin: plugin.clone(),
                    id: id.clone(),
                }),
                cx,
            )
            .detach();
        }),
    );
    let select = Tab::Plugin(slot.id.clone());
    tabs::tab(
        format!("right-tab-{}", slot.id),
        slot.title.clone().into(),
        selected == Some(&select),
        move |this, _, cx| this.select_right_tab(select.clone(), cx),
        Some(close),
        None,
        cx,
    )
}

fn overflow_button(kagan: &Kagan, cx: &mut Context<Kagan>) -> AnyElement {
    let menu = kagan
        .right
        .overflow_menu
        .as_ref()
        .map(|(menu, _)| menu.clone());
    let focus = kagan.right.overflow_focus.clone();
    div()
        .id("right-tab-more")
        .relative()
        .flex_shrink_0()
        .track_focus(&focus)
        .tab_stop(true)
        .key_context("PanelHeader")
        .rounded(px(radius_md(cx)))
        .focus(|add| add.border_1().border_color(cx.theme().ring))
        .on_action(cx.listener(|this, _: &ActivatePanelHeader, window, cx| {
            this.open_right_overflow(window, cx);
        }))
        .child(control(
            "right-tab-all",
            Facts {
                selected: Some(menu.is_some()),
                focus: Some(focus.clone()),
                ..Facts::button("All tabs")
            },
            Button::new("right-tab-all-button")
                .small()
                .ghost()
                .icon(IconName::ChevronRight)
                .selected(menu.is_some())
                .accessibility_label("All tabs")
                .tooltip("All tabs")
                .tab_stop(false)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.open_right_overflow(window, cx);
                })),
        ))
        .when_some(menu, |wrap, menu| {
            wrap.child(menu_popup(
                &menu,
                "right-tab-all-layer",
                "right-tab-all-menu",
                "All tabs",
            ))
        })
        .into_any_element()
}

fn plus_button(kagan: &Kagan, cx: &mut Context<Kagan>) -> AnyElement {
    let menu = kagan.right.menu.as_ref().map(|(menu, _)| menu.clone());
    let enabled = kagan.closed_right_panels().next().is_some()
        || kagan.can_open_browser(cx)
        || kagan.can_open_terminal(cx)
        || menu.is_some();
    let focus = kagan.right.add_focus.clone();
    div()
        .id("right-tab-plus")
        .relative()
        .flex_shrink_0()
        .track_focus(&focus)
        .tab_stop(true)
        .key_context("PanelHeader")
        .rounded(px(radius_md(cx)))
        .focus(|add| add.border_1().border_color(cx.theme().ring))
        .on_action(cx.listener(|this, _: &ActivatePanelHeader, window, cx| {
            this.open_right_menu(window, cx);
        }))
        .child(control(
            "right-tab-add",
            Facts {
                disabled: !enabled,
                selected: Some(menu.is_some()),
                focus: Some(focus),
                ..Facts::button("Add tab")
            },
            Button::new("right-tab-add-button")
                .small()
                .ghost()
                .icon(IconName::Plus)
                .disabled(!enabled)
                .selected(menu.is_some())
                .accessibility_label("Add tab")
                .tooltip("Add tab")
                .tab_stop(false)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.open_right_menu(window, cx);
                })),
        ))
        .when_some(menu, |wrap, menu| {
            wrap.child(menu_popup(
                &menu,
                "right-tab-menu-layer",
                "right-tab-menu",
                "Add tab",
            ))
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::tab_room;

    // A 320-point panel draws 208 points of tabs: 16 of side padding, three 24-point buttons and
    // the 8-point gap before each.
    #[test]
    fn the_tabs_get_the_panel_less_its_padding_buttons_and_gaps() {
        assert!((tab_room(320., 3, 8.) - 208.).abs() < 0.01);
        assert!((tab_room(320., 2, 8.) - 240.).abs() < 0.01);
    }
}
