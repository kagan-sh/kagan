use super::shelf::{self, FocusReturn, Which};
use super::{ActivateRow, EnterRow, Event, Sidebar};
use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Selectable, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use kg_domain::{Op, SkillOp};

use crate::kagan::controls::{bound_keys, tip};
use crate::theme::{SpaceStep, TypeScale as _, fixed, radius, row_height, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

#[derive(IntoElement)]
struct DoorTrigger {
    row: gpui_kit::Stateful<gpui_kit::Div>,
    selected: bool,
}

impl Selectable for DoorTrigger {
    fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.selected
    }
}

impl gpui_kit::RenderOnce for DoorTrigger {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        self.row
    }
}

struct RoomSpec {
    id: &'static str,
    focus_id: &'static str,
    title: &'static str,
    icon: IconName,
    selected: bool,
    hint: Option<SharedString>,
    trailing: Option<AnyElement>,
    value: Option<SharedString>,
    on_activate: fn(&mut Sidebar, &mut Window, &mut Context<Sidebar>),
}

pub(in crate::kagan) fn foot(
    sidebar: &mut Sidebar,
    activity: Option<AnyElement>,
    window: &mut Window,
    cx: &mut Context<Sidebar>,
) -> AnyElement {
    let usage = sidebar
        .usage
        .read(cx)
        .enabled()
        .then(|| crate::kagan::usage::control_for(&sidebar.usage, window, cx));
    let count = shelf::count(sidebar, cx);
    let measured = cx.entity().downgrade();
    v_flex()
        .flex_shrink_0()
        .w_full()
        .gap(px(space(SpaceStep::Xs, cx)))
        .when_some(activity, |foot, activity| {
            foot.child(div().w_full().min_w_0().child(activity))
        })
        .child(hairline("sidebar-hairline", cx))
        .child(rooms(sidebar, count, window, cx))
        .child(hairline("sidebar-util-hairline", cx))
        .child(util_bar(sidebar, usage, window, cx))
        .on_children_prepainted(move |bounds, window, cx| {
            let Some(bar) = bounds.last() else {
                return;
            };
            let width = bar.size.width;
            let measured = measured.clone();
            window.defer(cx, move |_, cx| {
                _ = measured.update(cx, |sidebar, cx| {
                    if sidebar.room != Some(width) {
                        sidebar.room = Some(width);
                        cx.notify();
                    }
                });
            });
        })
        .id("sidebar-foot")
        .ui_observe_as(Facts::label("List foot", "rooms and utilities"))
        .into_any_element()
}

pub(in crate::kagan) fn open_skills(cx: &mut gpui_kit::App) {
    crate::kagan::dispatch::logged(Op::Skill(SkillOp::Open), cx);
}

fn hairline(id: &'static str, cx: &App) -> AnyElement {
    div()
        .id(id)
        .w_full()
        .h(px(fixed::HAIRLINE))
        .bg(cx.theme().border)
        .into_any_element()
}

fn rooms(
    sidebar: &mut Sidebar,
    plugin_count: usize,
    window: &mut Window,
    cx: &mut Context<Sidebar>,
) -> AnyElement {
    let shows = sidebar.shown.as_ref();
    let in_archived = shows.is_some_and(|shows| shows.pages.archived);
    let in_automations = shows.is_some_and(|shows| shows.pages.automations);
    let in_skills = shows.is_some_and(|shows| shows.pages.skills);
    let muted = cx.theme().muted_foreground;

    let archived = (sidebar.archived > 0).then(|| {
        let count = sidebar.archived.to_string();
        let trailing = div()
            .flex_shrink_0()
            .font_family(cx.theme().mono_font_family.clone())
            .type_caption(cx)
            .text_color(muted)
            .child(count.clone())
            .into_any_element();
        room_row(
            sidebar,
            RoomSpec {
                id: "archived",
                focus_id: "archived-focus",
                title: "Archived",
                icon: IconName::Archive,
                selected: in_archived,
                hint: None,
                trailing: Some(trailing),
                value: Some(count.into()),
                on_activate: |_, _, cx| cx.emit(Event::Archived),
            },
            window,
            cx,
        )
    });

    let auto_key = bound_keys(&crate::kagan::OpenAutomations, cx);
    let auto_tip: SharedString = tip("Automations", &crate::kagan::OpenAutomations, cx).into();
    let automations = room_row(
        sidebar,
        RoomSpec {
            id: "automations-door",
            focus_id: "automations-door-focus",
            title: "Automations",
            icon: IconName::Clock,
            selected: in_automations,
            hint: Some(auto_tip),
            trailing: shortcut_hint(&auto_key, "automations-room", cx),
            value: in_automations.then(|| "shown".into()),
            on_activate: |_, _, cx| cx.emit(Event::Automations),
        },
        window,
        cx,
    );

    let skills_key = bound_keys(&crate::kagan::OpenSkills, cx);
    let skills_tip: SharedString = tip("Skills", &crate::kagan::OpenSkills, cx).into();
    let skills = room_row(
        sidebar,
        RoomSpec {
            id: "skills-door",
            focus_id: "skills-door-focus",
            title: "Skills",
            icon: IconName::BookOpen,
            selected: in_skills,
            hint: Some(skills_tip),
            trailing: shortcut_hint(&skills_key, "skills-room", cx),
            value: in_skills.then(|| "shown".into()),
            on_activate: |_, _, cx| open_skills(cx),
        },
        window,
        cx,
    );

    let plugins = door(sidebar, Which::Plugins, plugin_count, window, cx);

    v_flex()
        .id("sidebar-rooms")
        .w_full()
        .gap(px(fixed::GAP_TIGHT))
        .children(archived)
        .child(automations)
        .child(skills)
        .child(plugins)
        .into_any_element()
}

fn shortcut_hint(keys: &str, group: &'static str, cx: &App) -> Option<AnyElement> {
    if keys.is_empty() {
        return None;
    }
    Some(
        div()
            .flex_shrink_0()
            .type_caption(cx)
            .text_color(cx.theme().muted_foreground)
            .invisible()
            .group_hover(group, gpui_kit::Styled::visible)
            .child(keys.to_owned())
            .into_any_element(),
    )
}

fn room_row(
    sidebar: &mut Sidebar,
    spec: RoomSpec,
    window: &mut Window,
    cx: &mut Context<Sidebar>,
) -> AnyElement {
    let focus = crate::kagan::tab_stop(window, cx, spec.focus_id);
    sidebar.row_focus.insert(spec.id.to_owned(), focus.clone());
    let group_name = match spec.id {
        "automations-door" => "automations-room",
        "skills-door" => "skills-room",
        _ => "room-row",
    };
    let on_click_cb = spec.on_activate;
    let hint = spec.hint.clone();
    let row = room_face(
        spec.id,
        group_name,
        spec.icon,
        spec.title,
        spec.selected,
        spec.trailing,
        cx,
    );
    let mut container = div()
        .id(spec.id)
        .flex_shrink_0()
        .w_full()
        .key_context("SidebarRow")
        .track_focus(&focus)
        .rounded(px(radius(cx)))
        .border(px(crate::theme::FOCUS_WIDTH))
        .border_color(cx.theme().transparent)
        .focus_visible(|el| el.border_color(cx.theme().ring))
        .ui_observe_as(Facts {
            value: spec.value,
            focus: Some(focus),
            selected: Some(spec.selected),
            hint: spec.hint,
            ..Facts::button(spec.title)
        })
        .on_action(cx.listener(move |this, _: &ActivateRow, window, cx| {
            on_click_cb(this, window, cx);
        }))
        .on_action(cx.listener(move |this, _: &EnterRow, window, cx| {
            on_click_cb(this, window, cx);
        }))
        .on_click(cx.listener(move |this, _, window, cx| {
            on_click_cb(this, window, cx);
        }))
        .child(row);
    if let Some(hint) = hint {
        container =
            container.tooltip(move |window, cx| Tooltip::new(hint.clone()).build(window, cx));
    }
    container.into_any_element()
}

fn room_face(
    id: &str,
    group_name: &'static str,
    icon: IconName,
    title: &str,
    selected: bool,
    trailing: Option<AnyElement>,
    cx: &App,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let fg = cx.theme().foreground;
    let muted = cx.theme().muted_foreground;
    let hover = cx.theme().list_hover;
    let active = cx.theme().sidebar_accent;
    h_flex()
        .id(ElementId::Name(format!("{id}-button").into()))
        .group(group_name)
        .w_full()
        .h(px(row_height(cx)))
        .px(px(space(SpaceStep::Sm, cx)))
        .gap(px(space(SpaceStep::Sm, cx)))
        .items_center()
        .rounded(px(radius(cx)))
        .when(selected, |el| el.bg(active).text_color(fg))
        .when(!selected, |el| {
            el.text_color(muted)
                .hover(move |el| el.bg(hover).text_color(fg))
        })
        .child(
            Icon::new(icon)
                .small()
                .text_color(if selected { fg } else { muted }),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .type_body(cx)
                .text_ellipsis()
                .child(title.to_owned()),
        )
        .children(trailing)
}

// The Plugins room row: opens the plugins shelf upward.
pub(super) fn door(
    sidebar: &mut Sidebar,
    which: Which,
    count: usize,
    window: &mut Window,
    cx: &mut Context<Sidebar>,
) -> AnyElement {
    let focus = crate::kagan::tab_stop(
        window,
        cx,
        SharedString::from(format!("{}-focus", Which::id())),
    );
    sidebar
        .row_focus
        .insert(Which::id().to_owned(), focus.clone());
    let open = sidebar
        .shelf
        .as_ref()
        .is_some_and(|(shown, _)| *shown == which);
    let shelf = sidebar
        .shelf
        .as_ref()
        .filter(|(shown, _)| *shown == which)
        .map(|(_, shelf)| shelf.clone());
    let tip_text = Which::tooltip();
    let muted = cx.theme().muted_foreground;
    let trailing = h_flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(fixed::GAP_ICON))
        .when(count > 0, |row| {
            row.child(
                div()
                    .font_family(cx.theme().mono_font_family.clone())
                    .type_caption(cx)
                    .text_color(muted)
                    .child(count.to_string()),
            )
        })
        .child(Icon::new(IconName::ChevronUp).xsmall().text_color(muted))
        .into_any_element();
    let face = room_face(
        Which::id(),
        "plugins-room",
        IconName::Puzzle,
        Which::title(),
        open,
        Some(trailing),
        cx,
    );
    let trigger = DoorTrigger {
        row: face,
        selected: open,
    };
    let clicked = focus.clone();
    let owner = cx.entity();
    let mut popover = Popover::new(ElementId::Name(format!("{}-popover", Which::id()).into()))
        .anchor(Which::anchor())
        .appearance(false)
        .open(open)
        .trigger(trigger)
        .on_open_change(move |open, window, cx| {
            owner.update(cx, |sidebar, cx| {
                if *open {
                    window.focus(&clicked, cx);
                    sidebar.open_shelf(which, window, cx);
                } else {
                    sidebar.close_shelf(FocusReturn::Door, window, cx);
                }
            });
        });
    if let Some(shelf) = shelf {
        popover = popover
            .track_focus(&shelf.read(cx).focus)
            .content(move |_, _, _| shelf.clone());
    }
    let value = (count > 0).then(|| SharedString::from(format!("{count} doors")));
    div()
        .id(Which::id())
        .flex_shrink_0()
        .w_full()
        .key_context("SidebarRow")
        .track_focus(&focus)
        .rounded(px(radius(cx)))
        .tooltip(move |window, cx| Tooltip::new(tip_text).build(window, cx))
        .ui_observe_as(Facts {
            value,
            focus: Some(focus),
            selected: Some(open),
            hint: Some(SharedString::from(tip_text)),
            ..Facts::button(Which::title())
        })
        .border(px(crate::theme::FOCUS_WIDTH))
        .border_color(cx.theme().transparent)
        .focus_visible(|door| door.border_color(cx.theme().ring))
        .when(open, |door| door.border_color(cx.theme().ring))
        .on_action(cx.listener(move |this, _: &ActivateRow, window, cx| {
            this.open_shelf(which, window, cx);
        }))
        .on_action(cx.listener(move |this, _: &EnterRow, window, cx| {
            this.open_shelf(which, window, cx);
        }))
        .child(popover)
        .into_any_element()
}

fn util_bar(
    sidebar: &mut Sidebar,
    usage: Option<AnyElement>,
    window: &mut Window,
    cx: &mut Context<Sidebar>,
) -> AnyElement {
    let settings = settings_door(sidebar, window, cx);
    h_flex()
        .id("sidebar-util-bar")
        .w_full()
        .h(px(fixed::BAR_HEIGHT))
        .items_center()
        .justify_between()
        .gap(px(space(SpaceStep::Xs, cx)))
        .ui_observe_as(Facts::label("List foot", "utilities"))
        .child(usage.unwrap_or_else(|| div().into_any_element()))
        .child(settings)
        .into_any_element()
}

fn settings_door(
    sidebar: &mut Sidebar,
    window: &mut Window,
    cx: &mut Context<Sidebar>,
) -> AnyElement {
    let id = "settings-door";
    let focus = crate::kagan::tab_stop(window, cx, "settings-door-focus");
    sidebar.row_focus.insert(id.to_owned(), focus.clone());
    let selected = sidebar
        .shown
        .as_ref()
        .is_some_and(|shows| shows.in_settings);
    let hint: SharedString = tip("Settings", &crate::kagan::OpenSettings, cx).into();
    let muted = cx.theme().muted_foreground;
    let button = crate::design::Button::quiet("settings-door-button", "Settings")
        .tooltip(hint.clone())
        .skip_tab()
        .content(
            h_flex()
                .items_center()
                .gap(px(fixed::GAP_ICON))
                .child(Icon::new(IconName::Settings).small().text_color(muted))
                .child(div().type_body(cx).child("Settings")),
        );
    let button = if selected { button.selected() } else { button };
    div()
        .id(id)
        .flex_shrink_0()
        .key_context("SidebarRow")
        .track_focus(&focus)
        .rounded(px(radius(cx)))
        .ui_observe_as(Facts {
            value: selected.then(|| "shown".into()),
            focus: Some(focus),
            selected: Some(selected),
            hint: Some(hint),
            ..Facts::button("Settings")
        })
        .on_action(cx.listener(|_, _: &ActivateRow, _, cx| cx.emit(Event::Settings)))
        .on_action(cx.listener(|_, _: &EnterRow, _, cx| cx.emit(Event::Settings)))
        .on_click(cx.listener(|_, _, _, cx| cx.emit(Event::Settings)))
        .child(button)
        .into_any_element()
}
