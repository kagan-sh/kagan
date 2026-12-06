use super::{
    ActivateRow, EnterRow, ManagePlugins, NewPlugin, OpenRailMenu, Threads, surface_event,
};
use crate::kagan::OpenSkills;
use crate::kagan::plugin_actions::set_rail;
use crate::theme::TypeScale as _;
use std::collections::BTreeSet;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::{Icon, IconName, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, Context, DismissEvent, ElementId, Entity, FocusHandle, Focusable as _,
    InteractiveElement as _, IntoElement, ParentElement as _, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, anchored, deferred, div, px,
};
use kg_domain::{PluginId, RailAction, Thread};

use crate::kagan::surface::{self, OpenSurface};

use crate::kagan::controls::{control, reported, tip};
use crate::theme::{SpaceStep, Tone, radius_xs, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

use super::{ArchivedFooter, Event, Shows, Sidebar};

pub(in crate::kagan) fn rail(
    sidebar: &mut Sidebar,
    shows: &Shows,
    window: &mut Window,
    cx: &mut Context<Sidebar>,
) -> AnyElement {
    let manage_focus = crate::kagan::tab_stop(window, cx, "plugins-manage-focus");
    sidebar
        .row_focus
        .insert("plugins-manage".into(), manage_focus.clone());
    let skills_focus = crate::kagan::tab_stop(window, cx, "skills-focus");
    sidebar
        .row_focus
        .insert("skills".into(), skills_focus.clone());
    let mut plugins = BTreeSet::new();
    let (pages, tools): (Vec<_>, Vec<_>) = surface::nav_items(cx)
        .into_iter()
        .filter(|item| !sidebar.hidden_rail.contains(&item.plugin))
        .partition(|item| item.page);
    let tools: Vec<_> = tools
        .into_iter()
        .filter(|item| plugins.insert(item.plugin.clone()))
        .map(|item| rail_tool(sidebar, shows, item, window, cx))
        .collect();
    let pages: Vec<_> = pages
        .into_iter()
        .map(|item| rail_tool(sidebar, shows, item, window, cx))
        .collect();
    let top = v_flex()
        .id("rail-items")
        .ui_container()
        .w_full()
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .items_center()
        .gap(px(6.))
        .child(threads_home(sidebar, shows, window, cx))
        .child(skills_row(shows.pages.skills, &skills_focus, cx))
        .child(automations_row(shows.pages.automations, window, cx))
        .children(tools)
        .children(pages)
        .child(manage_row(manage_focus, cx))
        .child(new_plugin_row(window, cx));
    v_flex()
        .id("sidebar-rail")
        .track_focus(&sidebar.rail_focus)
        .ui_container()
        .w(px(crate::kagan::layout::RAIL_WIDTH))
        .h_full()
        .flex_shrink_0()
        .items_center()
        .gap(px(6.))
        .pt(px(space(SpaceStep::Md, cx)))
        .pb(px(space(SpaceStep::Md, cx)))
        .bg(cx.theme().sidebar)
        .child(super::brand_menu::button(sidebar, cx))
        .child(top)
        .child(crate::kagan::commands::rail_button(window, cx))
        .child(gear(shows.in_settings, window, cx))
        .into_any_element()
}

pub(super) fn gear(
    active: bool,
    window: &mut Window,
    cx: &mut Context<Sidebar>,
) -> impl IntoElement {
    let tip = crate::kagan::controls::tip("Settings", &crate::kagan::OpenSettings, cx);
    let focus = crate::kagan::tab_stop(window, cx, "settings-gear-focus");
    let button = Button::new("settings-gear-button")
        .small()
        .rounded(px(radius_xs(cx)))
        .icon(IconName::Settings)
        .accessibility_label("Settings")
        .tooltip(tip)
        .track_focus(&focus)
        .on_click(cx.listener(|_, _, _, cx| cx.emit(Event::Settings)));
    let button = button.ghost().selected(active);
    crate::kagan::controls::reported(
        "settings-gear",
        Facts {
            selected: Some(active),
            focus: Some(focus),
            ..Facts::button("Settings")
        },
        button,
    )
}

// One icon per plugin with a left tool, and one per center page. Its focus and id are kept for the
// keyboard and `kg ui`.
pub(super) fn rail_tool(
    sidebar: &mut Sidebar,
    shows: &Shows,
    item: surface::NavItem,
    window: &mut Window,
    cx: &mut Context<Sidebar>,
) -> AnyElement {
    let id = surface::row_id(&item.plugin, &item.id);
    let focus = crate::kagan::tab_stop(window, cx, SharedString::from(id.clone()));
    sidebar.row_focus.insert(id.clone(), focus.clone());
    let page = item.page;
    let plugin = item.plugin.clone();
    let list = sidebar.focus().clone();
    let menu = sidebar
        .rail_menu
        .as_ref()
        .filter(|(_, _, row)| row == &id)
        .map(|(menu, _, _)| menu.clone());
    let row = id.clone();
    let selected = if page {
        shows
            .page
            .as_ref()
            .is_some_and(|(plugin, id)| plugin == &item.plugin && id == &item.id)
    } else {
        shows
            .tool
            .as_ref()
            .is_some_and(|plugin| plugin == &item.plugin)
    };
    let icon = kg_plugins::PluginHost::try_global(cx)
        .and_then(|host| {
            host.read(cx)
                .icon(&item.plugin)
                .map(|bytes| Icon::default().data(bytes))
        })
        .unwrap_or_else(|| Icon::new(IconName::PanelLeft));
    let action = OpenSurface {
        plugin: item.plugin,
        id: item.id,
    };
    let keyboard = action.clone();
    let title = item.title;
    div()
        .id(ElementId::Name(id.into()))
        .flex_shrink_0()
        .relative()
        .track_focus(&focus)
        .key_context("SidebarRow RailIcon")
        .on_action({
            let keyboard = keyboard.clone();
            cx.listener(move |_, _: &ActivateRow, _, cx| {
                cx.emit(surface_event(page, selected, &keyboard));
            })
        })
        .on_action(cx.listener(move |_, _: &EnterRow, _, cx| {
            cx.emit(surface_event(page, selected, &keyboard));
        }))
        .on_action({
            let plugin = plugin.clone();
            cx.listener(move |this, _: &OpenRailMenu, window, cx| {
                this.open_rail_menu(row.clone(), &plugin, window, cx);
            })
        })
        .ui_observe_as(Facts {
            selected: Some(selected),
            focus: Some(focus),
            ..Facts::button(title.clone())
        })
        .child(
            Button::new(SharedString::from(format!(
                "{}-button",
                surface::row_id(&action.plugin, &action.id)
            )))
            .small()
            .rounded(px(radius_xs(cx)))
            .ghost()
            .selected(selected)
            .icon(icon)
            .accessibility_label(title.clone())
            .tooltip(title.clone())
            .tab_stop(false)
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(surface_event(page, selected, &action));
            })),
        )
        .when_some(menu, |row, menu| row.child(popup(menu)))
        .context_menu(move |menu, _, _| rail_menu(menu, &plugin, &list))
        .into_any_element()
}

impl Sidebar {
    // The keyboard's menu. It opens over the icon, takes focus, and returns focus to the icon when
    // closed, unless the item hid the icon, in which case focus stays on the list.
    fn open_rail_menu(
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

// One item builder for both menus. Hiding moves focus to the list first, because the icon leaves.
fn rail_menu(menu: PopupMenu, plugin: &PluginId, list: &FocusHandle) -> PopupMenu {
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

fn popup(menu: Entity<PopupMenu>) -> impl IntoElement {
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

fn skills_row(active: bool, focus: &FocusHandle, cx: &mut Context<Sidebar>) -> impl IntoElement {
    let click_focus = focus.clone();
    div()
        .id("skills-rail")
        .flex_shrink_0()
        .key_context("SidebarRow")
        .track_focus(focus)
        .ui_observe_as(Facts {
            focus: Some(focus.clone()),
            selected: Some(active),
            ..Facts::button("Skills")
        })
        .on_action(cx.listener(|_, _: &ActivateRow, _, cx| open_skills(cx)))
        .on_action(cx.listener(|_, _: &EnterRow, _, cx| open_skills(cx)))
        .child(
            Button::new("skills-rail-button")
                .small()
                .rounded(px(radius_xs(cx)))
                .icon(IconName::BookOpen)
                .accessibility_label("Skills")
                .tooltip(tip("Skills", &OpenSkills, cx))
                .ghost()
                .selected(active)
                .tab_stop(false)
                .on_click(cx.listener(move |_, _, window, cx| {
                    window.focus(&click_focus, cx);
                    open_skills(cx);
                })),
        )
}

fn automations_row(
    active: bool,
    window: &mut Window,
    cx: &mut Context<Sidebar>,
) -> impl IntoElement {
    let focus = crate::kagan::tab_stop(window, cx, "automations-focus");
    div()
        .id("automations-rail")
        .flex_shrink_0()
        .key_context("SidebarRow")
        .track_focus(&focus)
        .ui_observe_as(Facts {
            focus: Some(focus.clone()),
            selected: Some(active),
            ..Facts::button("Automations")
        })
        .on_action(cx.listener(|_, _: &ActivateRow, _, cx| cx.emit(Event::Automations)))
        .on_action(cx.listener(|_, _: &EnterRow, _, cx| cx.emit(Event::Automations)))
        .child(
            Button::new("automations-rail-button")
                .small()
                .rounded(px(radius_xs(cx)))
                .icon(IconName::RefreshCw)
                .accessibility_label("Automations")
                .tooltip("Automations")
                .ghost()
                .selected(active)
                .tab_stop(false)
                .track_focus(&focus)
                .on_click(cx.listener(|_, _, _, cx| cx.emit(Event::Automations))),
        )
}

fn open_skills(cx: &mut gpui_kit::App) {
    crate::kagan::dispatch::logged(kg_domain::Op::Skill(kg_domain::SkillOp::Open), cx);
}

pub(super) fn threads_home(
    sidebar: &mut Sidebar,
    shows: &Shows,
    window: &mut Window,
    cx: &mut Context<Sidebar>,
) -> impl IntoElement {
    let waiting = shows.waiting.map(|count| {
        div()
            .id("rail-waiting")
            .ui_observe_as(Facts {
                role: Role::Status,
                ..Facts::button(format!("{count} waiting"))
            })
            .absolute()
            .top_0()
            .right_0()
            .type_caption(cx)
            .text_color(Tone::Needs.color(cx))
            .child(count.to_string())
    });
    let current = shows.tool.is_none()
        && !shows.in_settings
        && !shows.pages.skills
        && !shows.pages.automations
        && shows.page.is_none();
    let focus = crate::kagan::tab_stop(window, cx, "threads-home-focus");
    sidebar.remember_row("threads-home", focus.clone());
    div()
        .relative()
        .flex_shrink_0()
        .child(reported(
            "threads-home",
            Facts {
                selected: Some(current),
                focus: Some(focus.clone()),
                ..Facts::button("Threads")
            },
            Button::new("threads-home-button")
                .small()
                .rounded(px(radius_xs(cx)))
                .ghost()
                .selected(current)
                .icon(gpui_kit::assets::IconName::House)
                .accessibility_label("Threads")
                .tooltip(tip("Threads", &Threads, cx))
                .track_focus(&focus)
                .on_click(cx.listener(|_, _, _, cx| cx.emit(Event::Threads))),
        ))
        .children(waiting)
}

pub(super) fn manage_row(manage_focus: FocusHandle, cx: &mut Context<Sidebar>) -> impl IntoElement {
    div()
        .id("plugins-manage")
        .flex_shrink_0()
        .key_context("SidebarRow")
        .track_focus(&manage_focus)
        .ui_observe_as(Facts {
            focus: Some(manage_focus.clone()),
            ..Facts::button("Manage plugins")
        })
        .on_action(cx.listener(|_, _: &ActivateRow, _, cx| {
            cx.emit(Event::ManagePlugins);
        }))
        .on_action(cx.listener(|_, _: &EnterRow, _, cx| {
            cx.emit(Event::ManagePlugins);
        }))
        .child(
            Button::new("plugins-manage-button")
                .small()
                .rounded(px(radius_xs(cx)))
                .ghost()
                .icon(gpui_kit::assets::IconName::Puzzle)
                .accessibility_label("Manage plugins")
                .tooltip(tip("Manage plugins", &ManagePlugins, cx))
                .tab_stop(false)
                .on_click(cx.listener(move |_, _, window, cx| {
                    window.focus(&manage_focus, cx);
                    cx.emit(Event::ManagePlugins);
                })),
        )
}

pub(super) fn new_plugin_row(window: &mut Window, cx: &mut Context<Sidebar>) -> impl IntoElement {
    let focus = crate::kagan::tab_stop(window, cx, "plugins-add-focus");
    div().flex_shrink_0().child(reported(
        "plugins-add",
        Facts {
            focus: Some(focus.clone()),
            ..Facts::button("New plugin…")
        },
        Button::new("plugins-add-button")
            .small()
            .rounded(px(radius_xs(cx)))
            .ghost()
            .icon(IconName::Plus)
            .accessibility_label("New plugin…")
            .tooltip(tip("New plugin…", &NewPlugin, cx))
            .track_focus(&focus)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(Event::NewPlugin))),
    ))
}

pub(super) fn footer(
    sidebar: &Sidebar,
    window: &mut Window,
    cx: &mut Context<Sidebar>,
) -> impl IntoElement {
    let archived_focus = crate::kagan::tab_stop(window, cx, "archived-focus");
    let add_focus = crate::kagan::tab_stop(window, cx, "add-project-focus");
    h_flex()
        .id("sidebar-add")
        .flex_shrink_0()
        .w_full()
        .pt(px(space(SpaceStep::Sm, cx)))
        .pb(px(space(SpaceStep::Md, cx)))
        .px(px(space(SpaceStep::Md, cx)))
        .justify_between()
        .items_center()
        .child(
            h_flex()
                .gap(px(space(SpaceStep::Xs, cx)))
                .items_center()
                .child(reported(
                    "add-project",
                    Facts {
                        focus: Some(add_focus.clone()),
                        ..Facts::button("Add project")
                    },
                    Button::new("add-project-control")
                        .small()
                        .ghost()
                        .icon(gpui_kit::assets::IconName::FolderPlus)
                        .accessibility_label("Add project")
                        .track_focus(&add_focus)
                        .tooltip(crate::kagan::controls::tip(
                            "Add project",
                            &crate::kagan::AddProject,
                            cx,
                        ))
                        .on_click(|_, window, cx| {
                            window.dispatch_action(Box::new(crate::kagan::AddProject), cx);
                        }),
                ))
                .when(sidebar.usage.read(cx).enabled(), |row| {
                    row.child(crate::kagan::usage::control_for(&sidebar.usage, window, cx))
                }),
        )
        .when(
            matches!(sidebar.archived_footer, ArchivedFooter::Shown),
            |footer| {
                footer.child(
                    div()
                        .id("archived")
                        .key_context("SidebarRow")
                        .track_focus(&archived_focus)
                        .ui_observe_as(Facts {
                            focus: Some(archived_focus.clone()),
                            ..Facts::button("Archived")
                        })
                        .on_action(
                            cx.listener(|_, _: &ActivateRow, _, cx| cx.emit(Event::Archived)),
                        )
                        .on_action(cx.listener(|_, _: &EnterRow, _, cx| cx.emit(Event::Archived)))
                        .child(
                            Button::new("archived-control")
                                .small()
                                .ghost()
                                .icon(gpui_kit::assets::IconName::Archive)
                                .accessibility_label("Archived")
                                .tooltip("Archived threads")
                                .tab_stop(false)
                                .on_click(cx.listener(move |_, _, window, cx| {
                                    window.focus(&archived_focus, cx);
                                    cx.emit(Event::Archived);
                                })),
                        ),
                )
            },
        )
}

// Same test as the Archived list, so the footer never opens an empty list.
pub(in crate::kagan) fn archived_footer(records: &[Thread]) -> ArchivedFooter {
    let any = records.iter().any(crate::kagan::archived::in_archived_list);
    if any {
        ArchivedFooter::Shown
    } else {
        ArchivedFooter::Hidden
    }
}
