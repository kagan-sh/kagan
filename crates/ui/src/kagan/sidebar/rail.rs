use super::shelf::{self, Door, FocusReturn, Mark, Opens, Which};
use super::{ActivateRow, EnterRow, Sidebar};
use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{Icon, Selectable, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, Window, div, px,
};
use kg_domain::{Op, SkillOp};

use crate::kagan::controls::{bound_keys, tip};

use crate::theme::{SpaceStep, TypeScale as _, fixed, radius, space};

#[derive(IntoElement)]
struct DoorTrigger {
    button: crate::design::Button,
    selected: bool,
}

impl Selectable for DoorTrigger {
    fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        if selected {
            self.button = self.button.selected();
        }
        self
    }

    fn is_selected(&self) -> bool {
        self.selected
    }
}

impl gpui_kit::RenderOnce for DoorTrigger {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        self.button
    }
}
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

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
    let readings = h_flex()
        .w_full()
        .items_center()
        .gap(px(space(SpaceStep::Xs, cx)))
        .when_some(activity, |row, activity| {
            row.child(div().flex_1().min_w_0().child(activity))
        })
        .children(usage);
    let measured = cx.entity().downgrade();
    v_flex()
        .flex_shrink_0()
        .w_full()
        .gap(px(space(SpaceStep::Xs, cx)))
        .child(readings)
        .child(
            div()
                .id("sidebar-hairline")
                .w_full()
                .h(px(fixed::HAIRLINE))
                .bg(cx.theme().border),
        )
        .child(doors(sidebar, count, window, cx))
        .on_children_prepainted(move |bounds, window, cx| {
            let Some(doors) = bounds.last() else {
                return;
            };
            let width = doors.size.width;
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
        .ui_observe_as(crate::ui_registry::Facts::label(
            "List foot",
            "readings and doors",
        ))
        .into_any_element()
}

pub(in crate::kagan) fn open_skills(cx: &mut gpui_kit::App) {
    crate::kagan::dispatch::logged(Op::Skill(SkillOp::Open), cx);
}

// The door under the hairline: a word, the plugin count, and the caret that says a card opens.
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
        SharedString::from(format!("{}-focus", which.id())),
    );
    sidebar
        .row_focus
        .insert(which.id().to_owned(), focus.clone());
    let open = sidebar
        .shelf
        .as_ref()
        .is_some_and(|(shown, _)| *shown == which);
    let shelf = sidebar
        .shelf
        .as_ref()
        .filter(|(shown, _)| *shown == which)
        .map(|(_, shelf)| shelf.clone());
    let tip = which.tooltip();
    let muted = cx.theme().muted_foreground;
    let trigger = DoorTrigger {
        button: crate::design::Button::quiet(format!("{}-button", which.id()), which.title())
            .tooltip(tip)
            .skip_tab()
            .content(
                h_flex()
                    .items_center()
                    .gap(px(fixed::GAP_ICON))
                    .child(div().type_body(cx).child(which.title()))
                    .when(which == Which::Plugins && count > 0, |row| {
                        row.child(
                            div()
                                .font_family(cx.theme().mono_font_family.clone())
                                .type_caption(cx)
                                .text_color(muted)
                                .child(count.to_string()),
                        )
                    })
                    .child(Icon::new(IconName::ChevronDown).xsmall().text_color(muted)),
            ),
        selected: open,
    };
    let clicked = focus.clone();
    let owner = cx.entity();
    let mut popover = Popover::new(ElementId::Name(format!("{}-popover", which.id()).into()))
        .anchor(which.anchor())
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
    let value = (which == Which::Plugins && count > 0)
        .then(|| SharedString::from(format!("{count} doors")));
    div()
        .id(which.id())
        .flex_shrink_0()
        .key_context("SidebarRow")
        .track_focus(&focus)
        .rounded(px(radius(cx)))
        .ui_observe_as(Facts {
            value,
            focus: Some(focus),
            selected: Some(open),
            hint: Some(SharedString::from(tip)),
            ..Facts::button(which.title())
        })
        // A 2-point ring, drawn only for keyboard focus; while a card is open the keyboard
        // returns here, so the ring stays on the door. The border is reserved at rest, so the
        // door never moves when the ring appears.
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

// The two doors on the foot's one 32-point line.
pub(super) fn doors(
    sidebar: &mut Sidebar,
    count: usize,
    window: &mut Window,
    cx: &mut Context<Sidebar>,
) -> AnyElement {
    h_flex()
        .id("sidebar-doors")
        .w_full()
        .h(px(fixed::DOOR_LINE))
        .items_center()
        .justify_between()
        .ui_observe_as(Facts::label("List foot", "doors"))
        .child(door(sidebar, Which::Kagan, count, window, cx))
        .child(door(sidebar, Which::Plugins, count, window, cx))
        .into_any_element()
}

// kagan's own rooms, each with the key that opens it from anywhere.
pub(super) fn rooms(sidebar: &Sidebar, cx: &App) -> Vec<Door> {
    let shows = sidebar.shown.as_ref();
    let key = |action: &dyn gpui_kit::Action| {
        let keys = bound_keys(action, cx);
        (!keys.is_empty()).then(|| SharedString::from(keys))
    };
    let skills = shows.is_some_and(|shows| shows.pages.skills);
    let automations = shows.is_some_and(|shows| shows.pages.automations);
    let settings = shows.is_some_and(|shows| shows.in_settings);
    let open_value = || Some(SharedString::from("shown"));
    vec![
        Door {
            id: "kagan-menu-usage".into(),
            title: "Usage".into(),
            mark: Mark::Icon(Box::new(Icon::new(IconName::ChartPie))),
            kind: None,
            key: key(&crate::kagan::OpenUsage),
            opens: Opens::Usage,
            selected: false,
            plugin: None,
            hint: SharedString::from(tip("Provider usage", &crate::kagan::OpenUsage, cx)),
            value: None,
        },
        Door {
            id: "kagan-menu-skills".into(),
            title: "Skills".into(),
            mark: Mark::Icon(Box::new(Icon::new(IconName::BookOpen))),
            kind: None,
            key: key(&crate::kagan::OpenSkills),
            opens: Opens::Skills,
            selected: skills,
            plugin: None,
            hint: SharedString::from(tip("Skills", &crate::kagan::OpenSkills, cx)),
            value: skills.then(open_value).flatten(),
        },
        Door {
            id: "kagan-menu-automations".into(),
            title: "Automations".into(),
            mark: Mark::Icon(Box::new(Icon::new(IconName::Clock))),
            kind: None,
            key: key(&crate::kagan::OpenAutomations),
            opens: Opens::Automations,
            selected: automations,
            plugin: None,
            hint: SharedString::from(tip("Automations", &crate::kagan::OpenAutomations, cx)),
            value: automations.then(open_value).flatten(),
        },
        Door {
            id: "kagan-menu-manage-plugins".into(),
            title: "Manage plugins…".into(),
            mark: Mark::Icon(Box::new(Icon::new(IconName::Puzzle))),
            kind: None,
            key: None,
            opens: Opens::ManagePlugins,
            selected: false,
            plugin: None,
            hint: SharedString::from("Manage plugins"),
            value: None,
        },
        Door {
            id: "kagan-menu-settings".into(),
            title: "Settings…".into(),
            mark: Mark::Icon(Box::new(Icon::new(IconName::Settings))),
            kind: None,
            key: key(&crate::kagan::OpenSettings),
            opens: Opens::Settings,
            selected: settings,
            plugin: None,
            hint: SharedString::from(tip("Settings", &crate::kagan::OpenSettings, cx)),
            value: settings.then(open_value).flatten(),
        },
    ]
}
