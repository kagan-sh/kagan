use crate::kagan::right::state::{ActivatePanelHeader, BUILT_IN, FULL_CONTEXT, Fill, ToggleFill};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, Context, ElementId, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use kg_domain::{Op, SurfaceOp};
use kg_kit::component::{ActiveTheme as _, h_flex};
use kg_kit::icons::IconName;

use crate::theme::{SpaceStep, TypeScale as _, fixed, space};

use super::tab::right_tab;
use super::tabs::{self, CloseTab};
use super::{Tab, plugin_body};
use crate::design::{tab_stop, text_width};
use crate::kagan::Kagan;
use crate::kagan::controls::menu_popup;
use crate::kagan::surface::slot::{Slot, body_id, fills};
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
        Tab::Details => Some(kagan.details.clone().into_any_element()),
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
    let pad = px(space(SpaceStep::Sm, cx));
    Some(
        div()
            .id(ElementId::Name(body_id(&slot.id).into()))
            .ui_container()
            .size_full()
            .when(!page, |body| body.p(pad))
            .when(page, gpui::Styled::overflow_hidden)
            // A web page is native and takes the mouse the window never sees, so it starts 8 points
            // inside the drawer, clear of the seam's divider band.
            .when(slot.web.is_some(), |body| {
                body.pl(gpui::px(crate::design::fixed::PAGE_INSET))
            })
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
    let mut tabs: Vec<(Tab, String, Option<usize>)> = Vec::new();
    for (tab, title) in BUILT_IN {
        if tab.available(kagan, cx) {
            let count = (tab == Tab::Questions)
                .then(|| kagan.pane_count(cx))
                .filter(|count| *count > 0);
            tabs.push((tab, title.to_owned(), count));
        }
    }
    for slot in &kagan.right.slots {
        tabs.push((Tab::Plugin(slot.id.clone()), slot.title.clone(), None));
    }
    if kagan.shows_a_thread(cx) {
        if kagan.tabs.browser {
            tabs.push((Tab::Browser, "Browser".to_owned(), None));
        }
        for number in kagan.tabs.numbers() {
            tabs.push((Tab::Terminal(number), format!("Terminal {number}"), None));
        }
        if kagan.tabs.preview.is_some() {
            tabs.push((Tab::Preview, "Preview".to_owned(), None));
        }
    }
    let widths: Vec<f32> = tabs
        .iter()
        .map(|(tab, title, count)| tab_width(title, tab, *count, window, cx))
        .collect();
    let chosen = selected.and_then(|selected| tabs.iter().position(|(tab, ..)| tab == selected));
    let waiting = tabs.iter().position(|(tab, ..)| *tab == Tab::Questions);
    let door = kagan.right_panel_door(cx);
    let full = kagan.right_drawn();
    let mut drawn = run(&widths, room(kagan, cx, door, false, full), chosen, waiting);
    let mut hidden = tabs.len() - drawn.len();
    if hidden > 0 {
        drawn = run(&widths, room(kagan, cx, door, true, full), chosen, waiting);
        hidden = tabs.len() - drawn.len();
    }
    let children: Vec<AnyElement> = drawn
        .into_iter()
        .filter_map(|at| {
            let (tab, title, count) = &tabs[at];
            Some(match tab {
                Tab::Questions | Tab::Changes | Tab::Details => {
                    built_in_tab(kagan, tab, title, *count, selected, window, cx)
                }
                Tab::Plugin(id) => {
                    let id = id.clone();
                    let focus = header_tab_stop(kagan, &id, window, cx);
                    let slot = kagan.right.slots.iter().find(|slot| slot.id == id)?;
                    plugin_tab(slot, selected, focus, cx)
                }
                Tab::Browser | Tab::Terminal(_) | Tab::Preview => {
                    let id = tab.id().into_owned();
                    let focus = header_tab_stop(kagan, &id, window, cx);
                    right_tab(tab, title, selected, focus, cx)
                }
            })
        })
        .collect();
    let gap = px(fixed::GAP_TIGHT);
    h_flex()
        .id("right-tab-bar")
        .ui_container()
        .flex_none()
        .w_full()
        .min_w_0()
        .items_center()
        .h(px(fixed::BAR_HEIGHT))
        .gap(gap)
        .pl(px(space(SpaceStep::Sm, cx) + leading_inset(kagan)))
        .pr(px(right_pad(kagan, cx)))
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
                .gap(gap)
                .children(children),
        )
        .when(hidden > 0, |bar| {
            bar.child(overflow_button(hidden, kagan, cx))
        })
        .when(door, |bar| bar.child(add_button(kagan, cx)))
        .when(full, |bar| bar.child(full_button(kagan, window, cx)))
        .into_any_element()
}

fn header_tab_stop(
    kagan: &mut Kagan,
    id: &str,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> gpui::FocusHandle {
    let focus = tab_stop(
        window,
        cx,
        ElementId::Name(crate::kagan::right::state::header_focus(id).into()),
    );
    kagan.right.headers.insert(id.to_owned(), focus.clone());
    focus
}

fn full_button(kagan: &Kagan, window: &mut Window, cx: &mut Context<Kagan>) -> AnyElement {
    let (icon, label) = match kagan.right.fill {
        Fill::Column => (IconName::Maximize, "Full screen"),
        Fill::Window => (IconName::Minimize, "Exit full screen"),
    };
    let focus = tab_stop(window, cx, "right-full-focus");
    div()
        .id("right-full")
        .key_context(FULL_CONTEXT)
        .on_action(cx.listener(|this, _: &ToggleFill, window, cx| this.toggle_fill(window, cx)))
        .ui_observe_as(Facts {
            selected: Some(kagan.right.fill == Fill::Window),
            focus: Some(focus.clone()),
            ..Facts::button(label)
        })
        .child(
            crate::design::IconButton::new("right-full-button", icon, label)
                .focus(&focus)
                .on_click(cx.listener(|this, _, window, cx| this.toggle_fill(window, cx))),
        )
        .into_any_element()
}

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
    width
        + crate::design::geometry::shell::RIGHT_TAB_PAD
        + if tab.closes() {
            crate::design::geometry::shell::RIGHT_TAB_CLOSE
        } else {
            0.
        }
        + crate::design::geometry::shell::RIGHT_TAB_SLACK
}

// The points the tabs get: the panel's drawn width, less the bar's two side paddings and each
// button with the gap before it.
fn tab_room(pane: f32, buttons: &[f32], gap: f32, sides: f32) -> f32 {
    pane - sides - buttons.iter().map(|width| width + gap).sum::<f32>()
}

// The room the tabs have, taken from the width the panel is drawn at, for the buttons beside them.
fn room(kagan: &Kagan, cx: &App, door: bool, overflow: bool, full: bool) -> f32 {
    let pane = kagan.right_pane_width(cx);
    let mut buttons = [0.; 3];
    let mut count = 0;
    if overflow {
        buttons[count] = fixed::BAR_GATE;
        count += 1;
    }
    if door {
        buttons[count] = fixed::BAR_DOOR;
        count += 1;
    }
    if full {
        buttons[count] = fixed::BAR_DOOR;
        count += 1;
    }
    tab_room(
        pane,
        &buttons[..count],
        fixed::GAP_TIGHT,
        space(SpaceStep::Sm, cx) + right_pad(kagan, cx) + leading_inset(kagan),
    )
}

fn right_pad(kagan: &Kagan, cx: &App) -> f32 {
    let sm = space(SpaceStep::Sm, cx);
    if kagan.full_screen() {
        crate::design::fixed::PAGE_INSET + space(SpaceStep::Md, cx) + fixed::ICON_SLOT + sm
    } else {
        sm
    }
}

// In Full screen the drawer takes the window's top-left, where macOS draws its window buttons.
fn leading_inset(kagan: &Kagan) -> f32 {
    if cfg!(target_os = "macos") && kagan.full_screen() {
        fixed::TRAFFIC_LIGHT_INSET
    } else {
        0.
    }
}

// The whole tabs the row draws, in order: the waiting Questions tab and the chosen tab always,
// then every other tab that still fits. What is left over becomes the `+N` gate.
fn run(widths: &[f32], room: f32, chosen: Option<usize>, waiting: Option<usize>) -> Vec<usize> {
    let gap = fixed::GAP_TIGHT;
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
    let focus = header_tab_stop(kagan, &id, window, cx);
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

fn plugin_tab(
    slot: &Slot,
    selected: Option<&Tab>,
    focus: gpui::FocusHandle,
    cx: &mut Context<Kagan>,
) -> AnyElement {
    let (plugin, id) = (slot.plugin.clone(), slot.contribution.clone());
    let close: CloseTab = (
        format!("right-tab-close-{}", slot.id).into(),
        Box::new(move |_, _, cx| {
            crate::kagan::dispatch::send(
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
        Some(focus),
        cx,
    )
}

fn overflow_button(hidden: usize, kagan: &Kagan, cx: &mut Context<Kagan>) -> AnyElement {
    let label = format!("+{hidden}");
    let name = "More tabs";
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
        .child(
            crate::design::Button::quiet("right-tab-all", label.clone())
                .accessible_name(name)
                .value(label.clone())
                .tooltip(name)
                .skip_tab()
                .when(menu.is_some(), crate::design::Button::selected)
                .content(
                    div()
                        .type_caption(cx)
                        .font_family(cx.theme().mono_font_family.clone())
                        .child(label),
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.open_right_overflow(window, cx);
                })),
        )
        .when_some(menu, |wrap, menu| {
            wrap.child(menu_popup(
                &menu,
                "right-tab-all-layer",
                "right-tab-all-menu",
                name,
            ))
        })
        .into_any_element()
}

fn add_button(kagan: &Kagan, cx: &mut Context<Kagan>) -> AnyElement {
    let menu = kagan.right.menu.as_ref().map(|(menu, _)| menu.clone());
    let focus = kagan.right.add_focus.clone();
    div()
        .id("right-tab-add")
        .ui_observe_as(Facts {
            selected: Some(menu.is_some()),
            focus: Some(focus.clone()),
            ..Facts::button("Add panel")
        })
        .relative()
        .flex_shrink_0()
        .track_focus(&focus)
        .tab_stop(true)
        .key_context("PanelHeader")
        .on_action(cx.listener(|this, _: &ActivatePanelHeader, window, cx| {
            this.open_right_menu(window, cx);
        }))
        .child(
            crate::design::IconButton::new("right-tab-add-button", IconName::Plus, "Add panel")
                .tooltip("Add a panel…")
                .focus(&focus)
                .when(menu.is_some(), crate::design::IconButton::selected)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.open_right_menu(window, cx);
                })),
        )
        .when_some(menu, |wrap, menu| {
            wrap.child(menu_popup(
                &menu,
                "right-tab-add-layer",
                "right-tab-add-menu",
                "Add panel",
            ))
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{run, tab_room};

    use crate::design::geometry::shell::RIGHT_DEFAULT_WIDTH;
    use crate::theme::fixed;

    // The bar pads 8 each side and leaves a 2-point gap before each button.
    #[test]
    fn the_tabs_get_the_panel_less_its_padding_buttons_and_gaps() {
        assert!((tab_room(320., &[32., 24., 24.], 2., 16.) - 218.).abs() < 0.01);
        assert!((tab_room(320., &[24., 24.], 2., 16.) - 252.).abs() < 0.01);
        assert!((tab_room(320., &[24.], 2., 16.) - 278.).abs() < 0.01);
    }

    // Two tabs of 60 fit in 124 points: 60 + 2 + 60.
    #[test]
    fn a_waiting_questions_tab_and_the_chosen_one_are_always_drawn() {
        let widths = vec![60., 60., 60., 60.];
        let drawn = run(&widths, 124., Some(3), Some(0));
        assert!(drawn.contains(&0), "the waiting Questions tab went");
        assert!(drawn.contains(&3), "the chosen tab went");
        assert_eq!(drawn, vec![0, 3], "only what fits is drawn");
    }

    #[test]
    fn everything_drawn_means_no_overflow_gate() {
        let widths = vec![60., 60.];
        assert_eq!(run(&widths, 122., Some(1), Some(0)), vec![0, 1]);
        assert_eq!(run(&widths, 121., Some(1), Some(0)), vec![0, 1]);
    }

    // The drawer's 280 points leave 212 beside the add and Full screen controls, or 178 with the
    // overflow count too; a tab past the room is gated, not drawn and cut.
    #[test]
    fn a_tab_past_the_280_point_drawers_room_is_gated() {
        let room = tab_room(
            RIGHT_DEFAULT_WIDTH,
            &[fixed::BAR_DOOR, fixed::BAR_DOOR],
            2.,
            16.,
        );
        assert!((room - 212.).abs() < 0.01, "the bar gives the tabs {room}");
        let narrow = tab_room(
            RIGHT_DEFAULT_WIDTH,
            &[fixed::BAR_GATE, fixed::BAR_DOOR, fixed::BAR_DOOR],
            2.,
            16.,
        );
        assert!((narrow - 178.).abs() < 0.01, "with overflow: {narrow}");
        assert_eq!(run(&[70., 60., 30.], room, Some(1), None), vec![0, 1, 2]);
        assert_eq!(run(&[70., 60., 80.], room, Some(1), None), vec![0, 1]);
    }

    #[test]
    fn three_short_tabs_fit_the_280_point_drawer() {
        let room = tab_room(
            RIGHT_DEFAULT_WIDTH,
            &[fixed::BAR_DOOR, fixed::BAR_DOOR],
            2.,
            16.,
        );
        assert_eq!(run(&[63., 50., 88.], room, Some(2), None), vec![0, 1, 2]);
        assert!(63. + 50. + 88. + 4. <= room);
    }
}
