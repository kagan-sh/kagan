use super::{ActivateRow, EnterRow, OpenRailMenu, surface_event};
use crate::design::IconButton;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::ContextMenuExt as _;
use gpui_kit::component::{Icon, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, Entity, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    div, px,
};
use kg_domain::{PluginId, Thread};

use crate::kagan::surface::{self, OpenSurface};

use crate::kagan::controls::{reported, tip};
use crate::theme::{SpaceStep, TypeScale as _, fixed, radius, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

mod menu;
mod more;

use super::{ArchivedFooter, Event, Shows, Sidebar};

pub(in crate::kagan) fn foot(
    sidebar: &mut Sidebar,
    shows: &Shows,
    activity: Option<AnyElement>,
    window: &mut Window,
    cx: &mut Context<Sidebar>,
) -> AnyElement {
    let add_focus = crate::kagan::tab_stop(window, cx, "add-project-focus");
    let archived_focus = crate::kagan::tab_stop(window, cx, "archived-focus");
    let mut fixed = Vec::new();
    fixed.push(add(&add_focus, cx));
    if sidebar.usage.read(cx).enabled() {
        fixed.push(crate::kagan::usage::control_for(&sidebar.usage, window, cx));
    }
    if matches!(sidebar.archived_footer, ArchivedFooter::Shown) {
        fixed.push(archived(&archived_focus, cx));
    }
    let mut tail = vec![
        super::menu::button(sidebar, cx).into_any_element(),
        gear(shows.in_settings, window, cx).into_any_element(),
    ];
    let mut fillers = fillers(sidebar, shows, window, cx);
    let room = rail_room(window, cx);
    let width = room.read(cx).0.unwrap_or_else(|| estimated_room(cx));
    let available = rail_fit(width, cx).saturating_sub(fixed.len() + tail.len());
    let hidden = if fillers.len() > available {
        fillers.split_off(available.saturating_sub(1))
    } else {
        Vec::new()
    };
    let hidden: Vec<RailIcon> = hidden.into_iter().map(|(icon, _)| icon).collect();
    // An icon behind More is not drawn, so the keyboard must not be sent to it.
    for icon in &hidden {
        sidebar.row_focus.remove(&icon.id.to_string());
    }
    let more = (!hidden.is_empty()).then(|| more::more(&hidden, window, cx));
    let row = h_flex()
        .id("sidebar-nav")
        .relative()
        .w_full()
        .items_center()
        .gap(px(space(SpaceStep::Xs, cx)))
        .children(fixed)
        .children(fillers.into_iter().map(|(_, element)| element))
        .children(more)
        .children(tail.drain(..));
    let measured = room.clone();
    let sidebar_view = cx.entity().downgrade();
    v_flex()
        .flex_shrink_0()
        .w_full()
        .gap(px(space(SpaceStep::Xs, cx)))
        .on_children_prepainted(move |bounds, window, cx| {
            let Some(row) = bounds.last() else {
                return;
            };
            let width = row.size.width;
            if measured.read(cx).0 == Some(width) {
                return;
            }
            let sidebar = sidebar_view.clone();
            let measured = measured.clone();
            window.defer(cx, move |_, cx| {
                measured.update(cx, |room, _| room.0 = Some(width));
                _ = sidebar.update(cx, |_, cx| cx.notify());
            });
        })
        .children(activity)
        .child(row)
        .id("sidebar-foot")
        .into_any_element()
}

// The icons between the doors: kagan's two pages, one per plugin tool and page, and the plugin
// door. A tool's icon is drawn once however many tools its plugin declares.
fn fillers(
    sidebar: &mut Sidebar,
    shows: &Shows,
    window: &mut Window,
    cx: &mut Context<Sidebar>,
) -> Vec<(RailIcon, AnyElement)> {
    let (tools, pages): (Vec<_>, Vec<_>) = surface::nav_items(cx).into_iter().fold(
        (Vec::new(), Vec::new()),
        |(mut tools, mut pages), item| {
            if sidebar.hidden_rail.contains(&item.plugin) {
                return (tools, pages);
            }
            if item.page {
                pages.push(item);
            } else if !tools
                .iter()
                .any(|tool: &surface::NavItem| tool.plugin == item.plugin)
            {
                tools.push(item);
            }
            (tools, pages)
        },
    );
    let skills = icon_row(
        sidebar,
        RailIcon::new(
            "skills-rail",
            "Skills",
            IconName::BookOpen,
            RailOpen::Skills,
        )
        .selected(shows.pages.skills),
        window,
        cx,
    );
    let automations = icon_row(
        sidebar,
        RailIcon::new(
            "automations-rail",
            "Automations",
            IconName::Clock,
            RailOpen::Automations,
        )
        .selected(shows.pages.automations),
        window,
        cx,
    );
    let mut fillers: Vec<(RailIcon, AnyElement)> = vec![
        (skills.0, skills.1.into_any_element()),
        (automations.0, automations.1.into_any_element()),
    ];
    for item in tools.into_iter().chain(pages) {
        fillers.push(rail_tool(sidebar, shows, item, window, cx));
    }
    let manage = icon_row(
        sidebar,
        RailIcon::new(
            "plugins-manage",
            "Manage plugins",
            IconName::Puzzle,
            RailOpen::ManagePlugins,
        ),
        window,
        cx,
    );
    fillers.push((manage.0, manage.1.into_any_element()));

    fillers
}

// The foot's row never wraps: the icons that do not fit at the window's width move into one More
// menu at the row's end, so Settings and every icon stay reachable.
#[derive(Default)]
struct RailRoom(Option<Pixels>);

fn rail_room(window: &mut Window, cx: &mut App) -> Entity<RailRoom> {
    window.use_keyed_state(ElementId::Name("rail-room".into()), cx, |_, _| {
        RailRoom::default()
    })
}

// The room before the first frame measures it: the narrowest the list may be drawn.
fn estimated_room(cx: &App) -> Pixels {
    px(crate::kagan::layout::LEFT_RANGE.0 - 2. * space(SpaceStep::Md, cx))
}

fn rail_fit(width: Pixels, cx: &App) -> usize {
    let pitch = px(fixed::ICON_SLOT + space(SpaceStep::Xs, cx));
    let mut slots = 0;
    let mut left = width;
    while left >= px(fixed::ICON_SLOT) {
        slots += 1;
        left -= pitch;
    }
    slots
}

// What one rail icon opens. The row and its entry in the More menu run the same thing.
#[derive(Clone)]
enum RailOpen {
    Skills,
    Automations,
    ManagePlugins,
    Surface {
        open: OpenSurface,
        page: bool,
        selected: bool,
    },
}

impl RailOpen {
    fn run(&self, cx: &mut Context<Sidebar>) {
        match self {
            Self::Skills => open_skills(cx),
            Self::Automations => cx.emit(Event::Automations),
            Self::ManagePlugins => cx.emit(Event::ManagePlugins),
            Self::Surface {
                open,
                page,
                selected,
            } => cx.emit(surface_event(*page, *selected, open)),
        }
    }
}

#[derive(Clone)]
enum RailMark {
    Icon(Box<Icon>),
    Letter(SharedString),
}

impl RailMark {
    // The mark as one menu row draws it.
    fn element(&self, cx: &App) -> AnyElement {
        match self {
            Self::Icon(icon) => icon.as_ref().clone().small().into_any_element(),
            Self::Letter(letter) => div()
                .w(px(fixed::MARK_SLOT))
                .type_caption(cx)
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .text_align(gpui_kit::TextAlign::Center)
                .child(letter.clone())
                .into_any_element(),
        }
    }
}

// One icon in the foot's row: its name, its mark, what it opens, and whether it is the one shown.
#[derive(Clone)]
struct RailIcon {
    id: SharedString,
    title: SharedString,
    mark: RailMark,
    open: RailOpen,
    selected: bool,
}

impl RailIcon {
    fn new(id: &str, title: &str, icon: impl Into<Icon>, open: RailOpen) -> Self {
        Self {
            id: SharedString::from(id.to_owned()),
            title: SharedString::from(title.to_owned()),
            mark: RailMark::Icon(Box::new(icon.into())),
            open,
            selected: false,
        }
    }

    fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }
}

// A plugin without an icon of its own draws its initial, so two plugins never share one glyph.
fn plugin_mark(plugin: &PluginId, title: &str, cx: &App) -> RailMark {
    let icon = kg_plugins::PluginHost::try_global(cx).and_then(|host| {
        host.read(cx)
            .icon(plugin)
            .map(|bytes| Icon::default().data(bytes))
    });
    if let Some(icon) = icon {
        return RailMark::Icon(Box::new(icon));
    }
    let letter = title
        .chars()
        .find(|letter| letter.is_alphanumeric())
        .map_or_default(|letter| letter.to_uppercase().to_string());
    RailMark::Letter(letter.into())
}

// One icon, one focus owner: the row takes the keyboard, and its own 24-point ghost button draws
// the mark and never adds a second focusable node for the same handle.
fn icon_row(
    sidebar: &mut Sidebar,
    icon: RailIcon,
    window: &mut Window,
    cx: &mut Context<Sidebar>,
) -> (
    RailIcon,
    crate::ui_registry::Observed<gpui_kit::Stateful<gpui_kit::Div>>,
) {
    let focus =
        crate::kagan::tab_stop(window, cx, SharedString::from(format!("{}-focus", icon.id)));
    sidebar.row_focus.insert(icon.id.to_string(), focus.clone());
    let click_focus = focus.clone();
    let pressed = icon.open.clone();
    let activate = icon.open.clone();
    let enter = icon.open.clone();
    let button = icon_button(&icon, cx, move |window, cx| {
        window.focus(&click_focus, cx);
        pressed.run(cx);
    });
    let row = div()
        .id(ElementId::Name(icon.id.clone()))
        .flex_shrink_0()
        .key_context("SidebarRow")
        .track_focus(&focus)
        .ui_observe_as(Facts {
            selected: Some(icon.selected),
            focus: Some(focus.clone()),
            ..Facts::button(icon.title.clone())
        })
        .on_action(cx.listener(move |_, _: &ActivateRow, _, cx| activate.run(cx)))
        .on_action(cx.listener(move |_, _: &EnterRow, _, cx| enter.run(cx)))
        .child(button);
    (icon, row)
}

fn icon_button(
    icon: &RailIcon,
    cx: &mut Context<Sidebar>,
    run: impl Fn(&mut Window, &mut Context<Sidebar>) + 'static,
) -> Button {
    let button = Button::new(ElementId::Name(format!("{}-button", icon.id).into()))
        .small()
        .ghost()
        .selected(icon.selected)
        .rounded(px(radius(cx)))
        .accessibility_label(icon.title.clone())
        .tooltip(icon.title.clone())
        .tab_stop(false)
        .on_click(cx.listener(move |_, _, window, cx| run(window, cx)));
    match &icon.mark {
        RailMark::Icon(mark) => button.icon(mark.as_ref().clone()),
        RailMark::Letter(letter) => button.w(px(fixed::ICON_SLOT)).child(
            div()
                .id(ElementId::Name(format!("{}-initial", icon.id).into()))
                .ui_container()
                .aria_label(letter.clone())
                .type_caption(cx)
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .child(letter.clone()),
        ),
    }
}

fn gear(active: bool, window: &mut Window, cx: &mut Context<Sidebar>) -> impl IntoElement {
    let tip = crate::kagan::controls::tip("Settings", &crate::kagan::OpenSettings, cx);
    let focus = crate::kagan::tab_stop(window, cx, "settings-gear-focus");
    let button = IconButton::new("settings-gear-button", IconName::Settings, "Settings")
        .tooltip(tip.clone())
        .selected(active)
        .rounded(radius(cx))
        .focus(&focus)
        .on_click(cx.listener(|_, _, _, cx| cx.emit(Event::Settings)));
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
fn rail_tool(
    sidebar: &mut Sidebar,
    shows: &Shows,
    item: surface::NavItem,
    window: &mut Window,
    cx: &mut Context<Sidebar>,
) -> (RailIcon, AnyElement) {
    let id = surface::row_id(&item.plugin, &item.id);
    let selected = if item.page {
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
    let icon = RailIcon {
        id: SharedString::from(id.clone()),
        title: SharedString::from(item.title.clone()),
        mark: plugin_mark(&item.plugin, &item.title, cx),
        open: RailOpen::Surface {
            open: OpenSurface {
                plugin: item.plugin.clone(),
                id: item.id,
            },
            page: item.page,
            selected,
        },
        selected,
    };
    let (icon, row) = icon_row(sidebar, icon, window, cx);
    let plugin = item.plugin;
    let list = sidebar.focus().clone();
    let menu = sidebar
        .rail_menu
        .as_ref()
        .filter(|(_, _, row)| row == &id)
        .map(|(menu, _, _)| menu.clone());
    let row_id = id.clone();
    let element = div()
        // Its own context sits above the row's, so the row keeps Enter and Space while `menu` and
        // Shift+F10 open the icon's own menu.
        .key_context("RailIcon")
        .child(
            row.on_action({
                let plugin = plugin.clone();
                cx.listener(move |this, _: &OpenRailMenu, window, cx| {
                    this.open_rail_menu(row_id.clone(), &plugin, window, cx);
                })
            })
            .when_some(menu, |row, menu| row.child(menu::popup(menu)))
            .context_menu(move |menu, _, _| menu::rail_menu(menu, &plugin, &list)),
        )
        .into_any_element();
    (icon, element)
}

fn add(focus: &FocusHandle, cx: &App) -> AnyElement {
    reported(
        "add-project",
        Facts {
            focus: Some(focus.clone()),
            ..Facts::button("Add project")
        },
        Button::new("add-project-control")
            .small()
            .ghost()
            .icon(gpui_kit::assets::IconName::FolderPlus)
            .accessibility_label("Add project")
            .track_focus(focus)
            .tooltip(tip("Add project", &crate::kagan::AddProject, cx))
            .on_click(|_, window, cx| {
                window.dispatch_action(Box::new(crate::kagan::AddProject), cx);
            }),
    )
    .into_any_element()
}

fn archived(focus: &FocusHandle, cx: &mut Context<Sidebar>) -> AnyElement {
    let click = focus.clone();
    div()
        .id("archived")
        .flex_shrink_0()
        .key_context("SidebarRow")
        .ui_observe_as(Facts {
            focus: Some(focus.clone()),
            ..Facts::button("Archived")
        })
        .on_action(cx.listener(|_, _: &ActivateRow, _, cx| cx.emit(Event::Archived)))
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
                    window.focus(&click, cx);
                    cx.emit(Event::Archived);
                })),
        )
        .into_any_element()
}

fn open_skills(cx: &mut gpui_kit::App) {
    crate::kagan::dispatch::logged(kg_domain::Op::Skill(kg_domain::SkillOp::Open), cx);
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
