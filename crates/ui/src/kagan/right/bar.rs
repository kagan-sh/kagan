use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, IconName, Selectable as _, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use kg_core::Workspace;
use kg_domain::{Op, SurfaceOp};

use crate::theme::{SpaceStep, TypeScale as _, fixed, radius, space};

use super::tabs::{self, CloseTab};
use super::{ActivatePanelHeader, BUILT_IN, Fill, Tab, plugin_body};
use crate::design;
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
                .p(px(space(SpaceStep::Sm, cx)))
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
            let count = (tab == Tab::Questions)
                .then(|| kagan.pane_count(cx))
                .filter(|count| *count > 0);
            let width = tab_width(title, &tab, count, window, cx);
            tabs.push((
                tab.clone(),
                built_in_tab(kagan, &tab, title, count, selected, window, cx),
                width,
            ));
        }
    }
    for slot in &kagan.right.slots {
        let width = tab_width(&slot.title, &Tab::Plugin(slot.id.clone()), None, window, cx);
        tabs.push((
            Tab::Plugin(slot.id.clone()),
            plugin_tab(slot, selected, cx),
            width,
        ));
    }
    if kagan.shows_a_thread(cx) {
        for (tab, title, drawn) in kagan.right_tabs(selected, cx) {
            let width = tab_width(&title, &tab, None, window, cx);
            tabs.push((tab, drawn, width));
        }
    }
    // A tab that does not fit goes whole into the `+N` gate; the row never shows half a label.
    let widths: Vec<f32> = tabs.iter().map(|(_, _, width)| *width).collect();
    let chosen = selected.and_then(|selected| tabs.iter().position(|(tab, _, _)| tab == selected));
    // A waiting Questions tab is always drawn, whatever the person chose.
    let waiting = tabs.iter().position(|(tab, _, _)| *tab == Tab::Questions);
    // The close is always there; the gate is there whenever a panel can open, so the `+` door
    // has a home even when every tab fits.
    let door = kagan.right_panel_door(cx);
    let mut drawn = run(&widths, room(kagan, window, cx, door), chosen, waiting, cx);
    let mut hidden = tabs.len() - drawn.len();
    if hidden > 0 && !door {
        drawn = run(&widths, room(kagan, window, cx, true), chosen, waiting, cx);
        hidden = tabs.len() - drawn.len();
    }
    let gate = hidden > 0 || door;
    h_flex()
        .id("right-tab-bar")
        .ui_container()
        .flex_none()
        .w_full()
        .min_w_0()
        .items_center()
        .h_9()
        .gap(px(space(SpaceStep::Xs, cx)))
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
                        .enumerate()
                        .filter(|(at, _)| drawn.contains(at))
                        .map(|(_, (_, tab, _))| tab),
                ),
        )
        .when(gate, |bar| bar.child(overflow_button(hidden, kagan, cx)))
        .child(close_button(kagan, window, cx))
        .into_any_element()
}

// A small labelled button is 8 points either side of its label, and a close is a 20-point icon.
const TAB_PAD: f32 = 16.;
const TAB_CLOSE: f32 = 20.;
// A few points of slack per tab, so a measured label never paints past its share.
const TAB_SLACK: f32 = 4.;
// The rail at the left edge is 48 points wide.
const RAIL: f32 = 48.;

fn tab_width(title: &str, tab: &Tab, count: Option<usize>, window: &mut Window, cx: &App) -> f32 {
    let family = cx.theme().font_family.clone();
    let size = crate::theme::type_body(cx);
    let mut width = text_width(title, &family, size, FontWeight::NORMAL, window);
    if let Some(count) = count {
        let mono = cx.theme().mono_font_family.clone();
        let caption = crate::theme::type_caption(cx);
        width += space(SpaceStep::Xs, cx)
            + text_width(
                &count.to_string(),
                &mono,
                caption,
                FontWeight::NORMAL,
                window,
            );
    }
    width + TAB_PAD + if tab.closes() { TAB_CLOSE } else { 0. } + TAB_SLACK
}

// The points the tabs get: the panel's drawn width, less the bar's side padding and each button
// with the gap before it.
fn tab_room(pane: f32, door: bool, gap: f32, pad: f32) -> f32 {
    pane - pad * 2.
        - f32::from(1 + u8::from(door)) * gap
        - fixed::BAR_CLOSE
        - if door { fixed::BAR_GATE } else { 0. }
}

// The room the tabs have, taken from the width the panel is drawn at, for the buttons beside them.
fn room(kagan: &Kagan, window: &mut Window, cx: &App, door: bool) -> f32 {
    let pane = if kagan.screen.drawn(screen::Side::Right) && !kagan.panes.right {
        super::WIDTH
    } else if kagan.right.fill == Fill::Window && kagan.panes.right {
        f32::from(window.viewport_size().width) - RAIL
    } else {
        super::WIDTH
    };
    tab_room(
        pane,
        door,
        space(SpaceStep::Xs, cx),
        space(SpaceStep::Sm, cx),
    )
}

// The whole tabs the row draws, in order: the waiting Questions tab and the chosen tab always,
// then every other tab that still fits. What is left over becomes the `+N` gate.
fn run(
    widths: &[f32],
    room: f32,
    chosen: Option<usize>,
    waiting: Option<usize>,
    cx: &App,
) -> Vec<usize> {
    let gap = space(SpaceStep::Xs, cx);
    let mut kept: Vec<usize> = waiting.into_iter().collect();
    if let Some(chosen) = chosen
        && !kept.contains(&chosen)
    {
        kept.push(chosen);
    }
    kept.sort_unstable();
    // Both tabs the row never drops count against the room first, so a tab drawn in between
    // cannot push one of them past the row's edge.
    let mut used: f32 = kept
        .iter()
        .enumerate()
        .map(|(at, &index)| {
            if at == 0 {
                widths[index]
            } else {
                widths[index] + gap
            }
        })
        .sum();
    let mut drawn = Vec::new();
    for (at, width) in widths.iter().enumerate() {
        if kept.contains(&at) {
            drawn.push(at);
        } else if used + width + gap <= room {
            used += width + gap;
            drawn.push(at);
        }
    }
    drawn
}

fn built_in_tab(
    kagan: &mut Kagan,
    tab: &Tab,
    title: &str,
    count: Option<usize>,
    selected: Option<&Tab>,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> AnyElement {
    let id = tab.id().into_owned();
    let focus = tab_stop(window, cx, ElementId::Name(super::header_focus(&id).into()));
    kagan.right.headers.insert(id.clone(), focus.clone());
    let active = selected == Some(tab);
    let header = format!("{id}-header");
    let select = tab.clone();
    let label = match count {
        Some(count) => tabs::TabLabel::counted(title, count),
        None => title.into(),
    };
    let tab = tabs::tab(
        header,
        label,
        active,
        move |this, _, cx| this.select_right_tab(select.clone(), cx),
        None,
        Some(focus),
        cx,
    );
    div()
        .id(ElementId::Name(id.into()))
        .ui_container()
        .flex_none()
        // A click switches the body and leaves the keyboard where it was: typing keeps going to the
        // terminal, and the window keys keep working. Only the keyboard's own walk takes a tab.
        .capture_any_mouse_down(|_, window, _| window.prevent_default())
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
        slot.title.clone(),
        selected == Some(&select),
        move |this, _, cx| this.select_right_tab(select.clone(), cx),
        Some(close),
        None,
        cx,
    )
}

fn overflow_button(hidden: usize, kagan: &Kagan, cx: &mut Context<Kagan>) -> AnyElement {
    // The count names the tabs the row had to hide; the `Open a panel…` door is not a tab, so with
    // nothing hidden the gate is the `+` alone.
    let label = if hidden > 0 {
        format!("+{hidden}")
    } else {
        "+".to_owned()
    };
    let name = if hidden > 0 { "More tabs" } else { "Panels" };
    let menu = kagan
        .right
        .overflow_menu
        .as_ref()
        .map(|(menu, _)| menu.clone());
    let focus = kagan.right.overflow_focus.clone();
    div()
        .id("right-tab-more")
        .ui_container()
        .relative()
        .flex_shrink_0()
        .track_focus(&focus)
        .tab_stop(true)
        .key_context("PanelHeader")
        .rounded_full()
        .border_1()
        .border_color(cx.theme().border)
        .when(menu.is_some(), |add| add.bg(cx.theme().secondary))
        .focus_visible(|add| add.border_1().border_color(cx.theme().ring))
        .on_action(cx.listener(|this, _: &ActivatePanelHeader, window, cx| {
            this.open_right_overflow(window, cx);
        }))
        .child(control(
            "right-tab-all",
            Facts {
                selected: Some(menu.is_some()),
                focus: Some(focus.clone()),
                value: Some(label.clone().into()),
                ..Facts::button(name)
            },
            Button::new("right-tab-all-button")
                .small()
                .ghost()
                .child(
                    div()
                        .type_caption(cx)
                        .font_family(cx.theme().mono_font_family.clone())
                        .child(label.clone()),
                )
                .selected(menu.is_some())
                .accessibility_label(name)
                .tooltip(name)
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
                "More tabs",
            ))
        })
        .when_some(
            kagan.right.menu.as_ref().map(|(menu, _)| menu.clone()),
            |wrap, menu| {
                wrap.child(menu_popup(
                    &menu,
                    "right-tab-menu-layer",
                    "right-tab-menu",
                    "Open a panel…",
                ))
            },
        )
        .into_any_element()
}

fn close_button(kagan: &Kagan, _window: &mut Window, cx: &mut Context<Kagan>) -> AnyElement {
    let focus = kagan.right.close_focus.clone();
    let focus_for = focus.clone();
    div()
        .id("right-tab-close")
        .ui_container()
        .flex_shrink_0()
        .track_focus(&focus)
        .tab_stop(true)
        .key_context("PanelHeader")
        .rounded(px(radius(cx)))
        .focus_visible(|door| door.border_1().border_color(cx.theme().ring))
        .on_action(cx.listener(|_, _: &ActivatePanelHeader, window, cx| {
            window.dispatch_action(Box::new(crate::kagan::ToggleRightSidebar), cx);
        }))
        .child(
            design::IconButton::new("right-tab-close-button", IconName::Close, "Close")
                .tooltip("Close  ⌘⌥B")
                .focus(&focus_for)
                .tab_stop(false)
                .on_click(|_, window, cx| {
                    window.dispatch_action(Box::new(crate::kagan::ToggleRightSidebar), cx);
                }),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{run, tab_room};
    use crate::kagan::right::WIDTH;

    // The bar pads 8 a side and leaves a 4-point gap before the 24-point close and the pill.
    #[test]
    fn the_tabs_get_the_panel_less_its_padding_buttons_and_gaps() {
        assert!((tab_room(320., true, 4., 8.) - 240.).abs() < 0.01);
        assert!((tab_room(320., false, 4., 8.) - 276.).abs() < 0.01);
    }

    // Two tabs of 60 fit in 128 points: 60 + 4 + 60.
    #[gpui_kit::test]
    fn a_waiting_questions_tab_and_the_chosen_one_are_always_drawn(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let widths = vec![60., 60., 60., 60.];
        cx.update(|cx| {
            let drawn = run(&widths, 128., Some(3), Some(0), cx);
            assert!(drawn.contains(&0), "the waiting Questions tab went");
            assert!(drawn.contains(&3), "the chosen tab went");
            assert_eq!(drawn, vec![0, 3], "only what fits is drawn");
        });
    }

    #[gpui_kit::test]
    fn everything_drawn_means_no_overflow_gate(cx: &mut gpui_kit::TestAppContext) {
        let widths = vec![60., 60.];
        cx.update(|cx| {
            assert_eq!(run(&widths, 124., Some(1), Some(0), cx), vec![0, 1]);
            assert_eq!(run(&widths, 123., Some(1), Some(0), cx), vec![0, 1]);
        });
    }

    // The drawer's 280 points leave 200 beside the close and the gate; a tab in the 200..216 band
    // is gated, not drawn and cut.
    #[gpui_kit::test]
    fn a_tab_past_the_280_point_drawers_room_is_gated(cx: &mut gpui_kit::TestAppContext) {
        let room = cx.update(|cx| {
            tab_room(
                WIDTH,
                true,
                crate::theme::space(crate::theme::SpaceStep::Xs, cx),
                crate::theme::space(crate::theme::SpaceStep::Sm, cx),
            )
        });
        assert!((room - 200.).abs() < 0.01, "the bar gives the tabs {room}");
        cx.update(|cx| {
            assert_eq!(
                run(&[70., 60., 58.], room, Some(1), None, cx),
                vec![0, 1, 2]
            );
            assert_eq!(
                run(&[70., 60., 74.], room, Some(1), None, cx),
                vec![0, 1],
                "212 points fit the old 216 but not the bar's real 200"
            );
        });
    }
}
