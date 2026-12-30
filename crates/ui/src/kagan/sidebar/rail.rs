use super::shelf::{self, FocusReturn};
use crate::kagan::sidebar::state::{ActivateRow, EnterRow, Event, PLUGINS_DOOR, Sidebar};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use kg_domain::{Op, SkillOp};
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::popover::Popover;
use kg_kit::component::tooltip::Tooltip;
use kg_kit::component::{Icon, Selectable, Sizable as _, h_flex, v_flex};
use kg_kit::icons::IconName;

use crate::kagan::controls::{bound_keys, tip};
use crate::theme::{SpaceStep, TypeScale as _, fixed, radius, row_height, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

#[derive(IntoElement)]
struct DoorTrigger {
    row: gpui::Stateful<gpui::Div>,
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

impl gpui::RenderOnce for DoorTrigger {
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
    footer: Option<AnyElement>,
    window: &mut Window,
    cx: &mut Context<Sidebar>,
) -> AnyElement {
    let count = shelf::count(sidebar, cx);
    let dock = footer_dock(sidebar, footer, window, cx);
    let measured = cx.entity().downgrade();
    v_flex()
        .flex_shrink_0()
        .w_full()
        .gap(px(space(SpaceStep::Xs, cx)))
        .child(hairline("sidebar-hairline", cx))
        .child(rooms(sidebar, count, window, cx))
        .when_some(activity, |foot, activity| {
            foot.child(div().w_full().min_w_0().child(activity))
        })
        .when_some(dock, |foot, dock| {
            foot.child(hairline("sidebar-util-hairline", cx))
                .child(dock)
        })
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

pub(in crate::kagan) fn open_skills(cx: &mut gpui::App) {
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
    let in_settings = shows.is_some_and(|shows| shows.in_settings);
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

    let auto_key = bound_keys(&crate::kagan::actions::OpenAutomations, cx);
    let auto_tip: SharedString =
        tip("Automations", &crate::kagan::actions::OpenAutomations, cx).into();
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

    let skills_key = bound_keys(&crate::kagan::actions::OpenSkills, cx);
    let skills_tip: SharedString = tip("Skills", &crate::kagan::actions::OpenSkills, cx).into();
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

    let plugins = door(sidebar, plugin_count, window, cx);

    let settings_key = bound_keys(&crate::kagan::actions::OpenSettings, cx);
    let settings_tip: SharedString =
        tip("Settings", &crate::kagan::actions::OpenSettings, cx).into();
    let settings = room_row(
        sidebar,
        RoomSpec {
            id: "settings-door",
            focus_id: "settings-door-focus",
            title: "Settings",
            icon: IconName::Settings,
            selected: in_settings,
            hint: Some(settings_tip),
            trailing: shortcut_hint(&settings_key, "settings-room", cx),
            value: in_settings.then(|| "shown".into()),
            on_activate: |_, _, cx| cx.emit(Event::Settings),
        },
        window,
        cx,
    );

    v_flex()
        .id("sidebar-rooms")
        .w_full()
        .gap(px(fixed::GAP_TIGHT))
        .children(archived)
        .child(automations)
        .child(skills)
        .child(plugins)
        .child(settings)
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
            .group_hover(group, gpui::Styled::visible)
            .child(keys.to_owned())
            .into_any_element(),
    )
}

fn row_frame(id: &'static str, focus: &gpui::FocusHandle, cx: &App) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex_shrink_0()
        .key_context("SidebarRow")
        .track_focus(focus)
        .rounded(px(radius(cx)))
        .border(px(crate::theme::FOCUS_WIDTH))
        .border_color(cx.theme().transparent)
        .focus_visible(|el| el.border_color(cx.theme().ring))
}

fn room_row(
    sidebar: &mut Sidebar,
    spec: RoomSpec,
    window: &mut Window,
    cx: &mut Context<Sidebar>,
) -> AnyElement {
    let focus = crate::design::tab_stop(window, cx, spec.focus_id);
    sidebar.row_focus.insert(spec.id.to_owned(), focus.clone());
    let group_name = match spec.id {
        "automations-door" => "automations-room",
        "skills-door" => "skills-room",
        "settings-door" => "settings-room",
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
    let mut container = row_frame(spec.id, &focus, cx)
        .w_full()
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
) -> gpui::Stateful<gpui::Div> {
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
    count: usize,
    window: &mut Window,
    cx: &mut Context<Sidebar>,
) -> AnyElement {
    let focus = crate::design::tab_stop(
        window,
        cx,
        SharedString::from(format!("{PLUGINS_DOOR}-focus")),
    );
    sidebar
        .row_focus
        .insert(PLUGINS_DOOR.to_owned(), focus.clone());
    let open = sidebar.shelf.is_some();
    let shelf = sidebar.shelf.clone();
    let tip_text = "Plugin tools and pages";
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
        PLUGINS_DOOR,
        "plugins-room",
        IconName::Puzzle,
        "Plugins",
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
    let mut popover = Popover::new(ElementId::Name(format!("{PLUGINS_DOOR}-popover").into()))
        .anchor(gpui::Anchor::BottomLeft)
        .appearance(false)
        .open(open)
        .trigger(trigger)
        .on_open_change(move |open, window, cx| {
            owner.update(cx, |sidebar, cx| {
                if *open {
                    window.focus(&clicked, cx);
                    sidebar.open_shelf(window, cx);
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
        .id(PLUGINS_DOOR)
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
            ..Facts::button("Plugins")
        })
        .border(px(crate::theme::FOCUS_WIDTH))
        .border_color(cx.theme().transparent)
        .focus_visible(|door| door.border_color(cx.theme().ring))
        .when(open, |door| door.border_color(cx.theme().ring))
        .on_action(cx.listener(move |this, _: &ActivateRow, window, cx| {
            this.open_shelf(window, cx);
        }))
        .on_action(cx.listener(move |this, _: &EnterRow, window, cx| {
            this.open_shelf(window, cx);
        }))
        .child(popover)
        .into_any_element()
}

fn footer_dock(
    sidebar: &mut Sidebar,
    footer: Option<AnyElement>,
    window: &mut Window,
    cx: &mut Context<Sidebar>,
) -> Option<AnyElement> {
    #[cfg(not(feature = "desktop"))]
    {
        let _ = (sidebar, footer, window, cx);
        None
    }
    #[cfg(feature = "desktop")]
    {
        let panels = crate::kagan::surface::footer_panels(cx);
        if panels.is_empty() {
            return None;
        }
        let open_footer = sidebar
            .shown
            .as_ref()
            .and_then(|shows| shows.footer.clone());
        let mut content = footer;
        let buttons: Vec<AnyElement> = panels
            .into_iter()
            .map(|panel| {
                let is_open = open_footer
                    .as_ref()
                    .is_some_and(|(p, id)| p == &panel.plugin && id == &panel.id);
                let body = is_open.then(|| content.take()).flatten();
                footer_button(sidebar, panel, is_open, body, window, cx)
            })
            .collect();
        Some(
            h_flex()
                .id("sidebar-util-bar")
                .w_full()
                .min_h(px(fixed::BAR_HEIGHT))
                .flex_wrap()
                .items_center()
                .gap(px(space(SpaceStep::Xs, cx)))
                .ui_observe_as(Facts::label("List foot", "plugin footer"))
                .children(buttons)
                .into_any_element(),
        )
    }
}

#[cfg(feature = "desktop")]
fn footer_face(
    id: &str,
    panel: &crate::kagan::surface::slot::Declared,
    strip_item: Option<&kg_plugins::StatusItem>,
    open: bool,
    cx: &App,
) -> gpui::Stateful<gpui::Div> {
    let icon = kg_plugins::PluginHost::try_global(cx).and_then(|host| {
        let host = host.read(cx);
        let bytes = host
            .panel_icon(&panel.plugin, &panel.id)
            .and_then(|rel| host.asset_icon(&panel.plugin, rel))
            .or_else(|| host.icon(&panel.plugin))?;
        Some(
            Icon::default()
                .data(bytes)
                .small()
                .text_color(cx.theme().muted_foreground),
        )
    });
    let value_color = strip_item.map_or(cx.theme().muted_foreground, |item| match item.tone {
        kg_plugins::StatusTone::Quiet => cx.theme().muted_foreground,
        kg_plugins::StatusTone::Busy => crate::theme::Tone::Busy.color(cx),
        kg_plugins::StatusTone::Needs => crate::theme::Tone::Needs.color(cx),
        kg_plugins::StatusTone::Failed => crate::theme::Tone::Failed.color(cx),
    });
    h_flex()
        .id(ElementId::Name(format!("{id}-btn").into()))
        .h(px(row_height(cx)))
        .px(px(space(SpaceStep::Sm, cx)))
        .gap(px(space(SpaceStep::Xs, cx)))
        .items_center()
        .rounded(px(radius(cx)))
        .when(open, |el| el.bg(cx.theme().sidebar_accent))
        .when(!open, |el| el.hover(|el| el.bg(cx.theme().list_hover)))
        .children(icon)
        .child(
            div()
                .type_caption(cx)
                .text_color(cx.theme().sidebar_foreground)
                .child(panel.title.clone()),
        )
        .when_some(strip_item, |el, item| {
            el.child(
                div()
                    .font_family(cx.theme().mono_font_family.clone())
                    .type_caption(cx)
                    .text_color(value_color)
                    .child(item.text.clone()),
            )
        })
}

#[cfg(feature = "desktop")]
fn footer_button(
    sidebar: &mut Sidebar,
    panel: crate::kagan::surface::slot::Declared,
    open: bool,
    body: Option<AnyElement>,
    window: &mut Window,
    cx: &mut Context<Sidebar>,
) -> AnyElement {
    let strip_item = kg_plugins::PluginStrip::global(cx).and_then(|strip| {
        strip
            .read(cx)
            .items()
            .find(|item| item.id == panel.plugin)
            .cloned()
    });
    let tip_text: SharedString = strip_item
        .as_ref()
        .and_then(|item| item.tooltip.clone())
        .unwrap_or_else(|| panel.title.clone())
        .into();
    let id = crate::kagan::surface::footer_row_id(&panel.plugin, &panel.id);
    let focus = crate::design::tab_stop(window, cx, ElementId::Name(format!("{id}-focus").into()));
    sidebar.row_focus.insert(id.clone(), focus.clone());
    let trigger = DoorTrigger {
        row: footer_face(&id, &panel, strip_item.as_ref(), open, cx),
        selected: open,
    };
    let owner = cx.entity();
    let surface_ref = crate::kagan::surface::state::OpenSurface {
        plugin: panel.plugin.clone(),
        id: panel.id.clone(),
    };
    let toggle_ref = surface_ref.clone();
    let mut popover = Popover::new(ElementId::Name(format!("{id}-popover").into()))
        .anchor(gpui::Anchor::BottomLeft)
        .appearance(false)
        .beyond_window(false)
        .open(open)
        .trigger(trigger)
        .on_open_change(move |next, _, cx| {
            owner.update(cx, |_, cx| {
                if *next {
                    cx.emit(Event::OpenSurface(surface_ref.clone()));
                } else {
                    cx.emit(Event::CloseSurface(surface_ref.clone()));
                }
            });
        });
    if let Some(body) = body {
        let slot = std::rc::Rc::new(std::cell::RefCell::new(Some(body)));
        popover = popover.content(move |_, _, _| {
            slot.borrow_mut()
                .take()
                .unwrap_or_else(|| div().into_any_element())
        });
    }
    let toggle_activate = toggle_ref.clone();
    div()
        .id(ElementId::Name(id.into()))
        .flex_shrink_0()
        .key_context("SidebarRow")
        .track_focus(&focus)
        .rounded(px(radius(cx)))
        .border(px(crate::theme::FOCUS_WIDTH))
        .border_color(cx.theme().transparent)
        .focus_visible(|el| el.border_color(cx.theme().ring))
        .on_action(cx.listener(move |_, _: &ActivateRow, _, cx| {
            if open {
                cx.emit(Event::CloseSurface(toggle_activate.clone()));
            } else {
                cx.emit(Event::OpenSurface(toggle_activate.clone()));
            }
        }))
        .on_action(cx.listener(move |_, _: &EnterRow, _, cx| {
            if open {
                cx.emit(Event::CloseSurface(toggle_ref.clone()));
            } else {
                cx.emit(Event::OpenSurface(toggle_ref.clone()));
            }
        }))
        .tooltip(move |window, cx| Tooltip::new(tip_text.clone()).build(window, cx))
        .ui_observe_as(Facts {
            focus: Some(focus),
            selected: Some(open),
            ..Facts::button(panel.title)
        })
        .child(popover)
        .into_any_element()
}
