//! The foot's two doors and the card each opens: kagan's own rooms, and one named row per plugin
//! tool or page.

use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, App, AppContext as _, Context, DismissEvent, ElementId, Entity,
    FocusHandle, Focusable as _, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement as _, Render, Role, ScrollHandle, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, WeakEntity, Window, div, px,
};
use kg_domain::{PluginId, RailAction};

use super::{Event, Sidebar, surface_event};
use crate::design::{self, TypeScale as _};

use crate::kagan::surface::{self, OpenSurface};
use crate::theme::{SpaceStep, fixed, radius, row_height, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

mod rows;

use rows::{empty_row, mark, plugin_mark};

/// One door under the hairline, and the card it opens.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Which {
    Kagan,
    Plugins,
}

impl Which {
    pub(super) fn id(self) -> &'static str {
        match self {
            Self::Kagan => "kagan-door",
            Self::Plugins => super::PLUGINS_DOOR,
        }
    }

    pub(super) fn card(self) -> &'static str {
        match self {
            Self::Kagan => "kagan-menu",
            Self::Plugins => "plugins-shelf",
        }
    }

    pub(super) fn title(self) -> &'static str {
        match self {
            Self::Kagan => "kagan",
            Self::Plugins => "Plugins",
        }
    }

    pub(super) fn tooltip(self) -> &'static str {
        match self {
            Self::Kagan => "Usage, Skills, Automations and Settings",
            Self::Plugins => "Plugin tools and pages",
        }
    }

    pub(super) fn anchor(self) -> Anchor {
        match self {
            Self::Kagan => Anchor::BottomLeft,
            Self::Plugins => Anchor::BottomRight,
        }
    }
}

#[derive(Clone)]
pub(super) enum Mark {
    Icon(Box<Icon>),
    Letter(SharedString),
}

#[derive(Clone)]
pub(super) enum Opens {
    Usage,
    Skills,
    Automations,
    ManagePlugins,
    Settings,
    Surface { open: OpenSurface, page: bool },
}

#[derive(Clone)]
pub(super) struct Door {
    pub(super) id: SharedString,
    pub(super) title: SharedString,
    pub(super) mark: Mark,
    // `Tool` or `Page` on the shelf; None in kagan's menu.
    pub(super) kind: Option<&'static str>,
    // The live key in kagan's menu; None on the shelf.
    pub(super) key: Option<SharedString>,
    pub(super) opens: Opens,
    pub(super) selected: bool,
    pub(super) plugin: Option<PluginId>,
    pub(super) hint: SharedString,
    // Built once with the row; the value a reader hears does not change while it is open.
    pub(super) value: Option<SharedString>,
}

/// Where the keyboard goes when a card closes.
#[derive(Clone, Copy)]
pub(super) enum FocusReturn {
    /// Back to the door that opened the card.
    Door,
    /// Leave the keyboard alone; the caller moves it.
    Leave,
}

/// The card under a door: a fixed list of rooms, or the plugin shelf.
pub(super) struct Shelf {
    which: Which,
    // The shelf's rows; the manage row is its footer, one more row in the cursor's list.
    doors: Vec<Door>,
    footer: Option<Door>,
    cursor: usize,
    width: f32,
    pub(super) focus: FocusHandle,
    scroll: ScrollHandle,
    sidebar: WeakEntity<Sidebar>,
    hide: Option<(Entity<PopupMenu>, Subscription)>,
}

impl Shelf {
    fn new(
        which: Which,
        doors: Vec<Door>,
        footer: Option<Door>,
        width: f32,
        sidebar: WeakEntity<Sidebar>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            which,
            doors,
            footer,
            cursor: 0,
            width,
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            sidebar,
            hide: None,
        }
    }

    // Every row the cursor can stand on: the doors, then the footer.
    fn rows(&self) -> impl Iterator<Item = &Door> {
        self.doors.iter().chain(self.footer.iter())
    }

    fn len(&self) -> usize {
        self.doors.len() + usize::from(self.footer.is_some())
    }

    fn move_to(&mut self, next: bool, cx: &mut Context<Self>) {
        let last = self.len().saturating_sub(1);
        self.cursor = if next {
            (self.cursor + 1).min(last)
        } else {
            self.cursor.saturating_sub(1)
        };
        self.scroll
            .scroll_to_item(self.cursor.min(self.doors.len().saturating_sub(1)));
        cx.notify();
    }

    fn pick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(door) = self.rows().nth(self.cursor).cloned() else {
            return;
        };
        let Some(sidebar) = self.sidebar.upgrade() else {
            return;
        };
        sidebar.update(cx, |sidebar, cx| {
            sidebar.close_shelf(FocusReturn::Door, window, cx);
            sidebar.run_door(&door.opens, door.selected, cx);
        });
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let which = self.which;
        let Some(sidebar) = self.sidebar.upgrade() else {
            return;
        };
        sidebar.update(cx, |sidebar, cx| {
            let focus = sidebar.row_focus.get(which.id()).cloned();
            sidebar.close_shelf(FocusReturn::Leave, window, cx);
            // The popover moves focus back to whatever was focused before it opened, so the door
            // takes the keyboard after the frame rather than losing it to nothing.
            if let Some(focus) = focus {
                window.defer(cx, move |window, cx| window.focus(&focus, cx));
            }
        });
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let hide = (key == "f10" && event.keystroke.modifiers.shift) || key == "menu";
        if !matches!(key, "up" | "down" | "enter" | "space" | "escape") && !hide {
            return;
        }
        cx.stop_propagation();
        match key {
            "up" => self.move_to(false, cx),
            "down" => self.move_to(true, cx),
            "enter" | "space" => self.pick(window, cx),
            "escape" => self.close(window, cx),
            _ => self.open_hide(window, cx),
        }
    }

    // Shift+F10 or the Menu key on a plugin's row offers the one action that takes its door away.
    fn open_hide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.hide.is_some() {
            return;
        }
        let Some(plugin) = self
            .rows()
            .nth(self.cursor)
            .and_then(|door| door.plugin.clone())
        else {
            return;
        };
        let sidebar = self.sidebar.clone();
        let menu = PopupMenu::build(window, cx, |menu, _, _| {
            hide_menu(menu, plugin.clone(), sidebar.clone())
        });
        let back = self.focus.clone();
        let dismiss = cx.subscribe_in(
            &menu,
            window,
            move |this, menu, _: &DismissEvent, window, cx| {
                this.hide = None;
                let kept = menu.read(cx).focus_handle(cx).contains_focused(window, cx);
                if kept || window.focused(cx).is_none() {
                    window.focus(&back, cx);
                }
                cx.notify();
            },
        );
        menu.read(cx).focus_handle(cx).focus(window, cx);
        self.hide = Some((menu, dismiss));
        cx.notify();
    }
}

impl Render for Shelf {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows: Vec<AnyElement> = self
            .doors
            .iter()
            .enumerate()
            .map(|(index, door)| self.row(door, index, cx))
            .collect();
        let body = v_flex()
            .id(format!("{}-body", self.which.card()))
            .flex_shrink(0.)
            .track_scroll(&self.scroll)
            .overflow_y_scroll()
            .when(self.which == Which::Plugins, |body| {
                body.max_h(px(row_height(cx) * fixed::SHELF_ROWS))
            })
            .pr(px(space(SpaceStep::Xs, cx)))
            .children(rows)
            .vertical_scrollbar(&self.scroll);
        let empty = self.doors.is_empty().then(|| empty_row(cx));
        div()
            .id(self.which.card())
            .flex()
            .flex_col()
            .ui_observe_as(Facts {
                role: Role::Menu,
                value: Some(self.len().to_string().into()),
                ..Facts::button(self.which.title())
            })
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                this.key(event, window, cx);
            }))
            .child(
                design::popover::card(
                    if self.which == Which::Kagan {
                        "kagan-menu-card"
                    } else {
                        "plugins-shelf-card"
                    },
                    design::popover::Width::At(self.width),
                    cx,
                )
                .flex()
                .flex_col()
                .child(self.header(cx))
                .children(empty)
                .child(body)
                .children(self.footer(cx)),
            )
            .into_any_element()
    }
}

impl Shelf {
    fn header(&self, cx: &App) -> AnyElement {
        if self.which != Which::Plugins {
            return div().into_any_element();
        }
        h_flex()
            .id("plugins-shelf-head")
            .h(px(fixed::ICON_SLOT))
            .w_full()
            .items_center()
            .justify_between()
            .px(px(space(SpaceStep::Sm, cx)))
            .child(
                div()
                    .type_caption(cx)
                    .text_color(cx.theme().muted_foreground)
                    .child("Plugins"),
            )
            .child(
                div()
                    .font_family(cx.theme().mono_font_family.clone())
                    .type_caption(cx)
                    .text_color(cx.theme().muted_foreground)
                    .child(self.doors.len().to_string()),
            )
            .into_any_element()
    }

    fn footer(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let door = self.footer.as_ref()?;
        Some(
            div()
                .flex_shrink(0.)
                .border_t_1()
                .border_color(cx.theme().border)
                .mt(px(space(SpaceStep::Sm, cx)))
                .pt(px(space(SpaceStep::Sm, cx)))
                .child(self.row(door, self.doors.len(), cx))
                .into_any_element(),
        )
    }

    fn row(&self, door: &Door, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let cursor = index == self.cursor;
        let weak = self.sidebar.clone();
        let opens = door.opens.clone();
        let selected = door.selected;
        let menu = self
            .hide
            .as_ref()
            .filter(|_| cursor)
            .map(|(menu, _)| menu.clone());
        let plugin = door.plugin.clone();
        let list = self.sidebar.clone();
        let row = h_flex()
            .id(ElementId::Name(door.id.clone()))
            .flex_shrink(0.)
            .w_full()
            .h(px(row_height(cx)))
            .px(px(space(SpaceStep::Sm, cx)))
            .gap(px(space(SpaceStep::Sm, cx)))
            .items_center()
            .rounded(px(radius(cx) / 2.))
            .when(cursor, |row| row.bg(cx.theme().sidebar_accent))
            .when(!cursor, |row| {
                row.hover(|row| row.bg(cx.theme().list_hover))
            })
            .tooltip({
                let hint = door.hint.clone();
                move |window, cx| Tooltip::new(hint.clone()).build(window, cx)
            })
            .aria_label(door.title.clone())
            .ui_observe_as(Facts {
                role: Role::MenuItem,
                selected: Some(cursor),
                hint: Some(door.hint.clone()),
                value: door.value.clone(),
                ..Facts::button(door.title.clone())
            })
            .child(mark(&door.mark, &door.id, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .type_body(cx)
                    .child(door.title.clone()),
            )
            .when_some(door.kind, |row, kind| {
                row.child(
                    div()
                        .font_family(cx.theme().mono_font_family.clone())
                        .type_caption(cx)
                        .text_color(cx.theme().muted_foreground)
                        .child(kind),
                )
            })
            .when_some(door.key.clone(), |row, key| {
                row.child(
                    div()
                        .font_family(cx.theme().mono_font_family.clone())
                        .type_caption(cx)
                        .text_color(cx.theme().muted_foreground)
                        .child(key),
                )
            })
            .on_click(move |_, window, cx| {
                _ = weak.update(cx, |sidebar, cx| {
                    sidebar.close_shelf(FocusReturn::Door, window, cx);
                    sidebar.run_door(&opens, selected, cx);
                });
            })
            .when_some(menu, |row, menu| {
                row.child(crate::kagan::controls::menu_popup_above(
                    &menu,
                    "shelf-hide-layer",
                    "shelf-hide-menu",
                    "Hide from shelf",
                ))
            });
        let Some(plugin) = plugin else {
            return row.into_any_element();
        };
        row.context_menu(move |menu, _, _| hide_menu(menu, plugin.clone(), list.clone()))
            .into_any_element()
    }
}

fn hide_menu(menu: PopupMenu, plugin: PluginId, sidebar: WeakEntity<Sidebar>) -> PopupMenu {
    menu.item(
        PopupMenuItem::element(|_, _| {
            div()
                .id("rail-hide")
                .ui_observe_as(Facts {
                    role: Role::MenuItem,
                    ..Facts::button("Hide from shelf")
                })
                .child("Hide from shelf")
        })
        .on_click(move |_, window, cx| {
            _ = sidebar.update(cx, |sidebar, cx| {
                sidebar.shelf = None;
                window.focus(sidebar.focus(), cx);
                crate::kagan::plugin_actions::set_rail(plugin.clone(), RailAction::Hide, cx);
                cx.notify();
            });
        }),
    )
}

pub(super) fn count(sidebar: &Sidebar, cx: &App) -> usize {
    surface::doors(cx)
        .iter()
        .filter(|item| !sidebar.hidden_rail.contains(&item.plugin))
        .count()
}

// The shelf's last, always-visible row.
fn manage_door() -> Door {
    Door {
        id: "plugins-manage".into(),
        title: "Manage plugins…".into(),
        mark: Mark::Icon(Box::new(Icon::new(IconName::Puzzle))),
        kind: None,
        key: None,
        opens: Opens::ManagePlugins,
        selected: false,
        plugin: None,
        hint: "Manage plugins".into(),
        value: None,
    }
}

// The plugin doors the shelf draws, in the order the rows read: each plugin's left tool once,
// then its pages.
fn plugin_doors(sidebar: &Sidebar, cx: &App) -> Vec<Door> {
    let shows = sidebar.shown.as_ref();
    surface::doors(cx)
        .into_iter()
        .filter(|item| !sidebar.hidden_rail.contains(&item.plugin))
        .map(|item| {
            let id = surface::row_id(&item.plugin, &item.id);
            let selected = match (item.page, shows) {
                (true, Some(shows)) => {
                    shows.page.as_ref() == Some(&(item.plugin.clone(), item.id.clone()))
                }
                (false, Some(shows)) => shows.tool.as_ref() == Some(&item.plugin),
                _ => false,
            };
            let kind = if item.page { "Page" } else { "Tool" };
            Door {
                id: id.clone().into(),
                title: item.title.clone().into(),
                mark: plugin_mark(&item.plugin, &item.title, cx),
                kind: Some(kind),
                key: None,
                opens: Opens::Surface {
                    open: OpenSurface {
                        plugin: item.plugin.clone(),
                        id: item.id.clone(),
                    },
                    page: item.page,
                },
                selected,
                value: Some(SharedString::from(format!("{kind} in {}", item.plugin))),
                hint: SharedString::from(format!(
                    "{} in {}",
                    item.title,
                    surface::plugin_title(&item.plugin, cx)
                )),
                plugin: Some(item.plugin),
            }
        })
        .collect()
}

impl Sidebar {
    pub(super) fn open_shelf(&mut self, which: Which, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .shelf
            .as_ref()
            .is_some_and(|(shown, _)| *shown == which)
        {
            return;
        }
        let (doors, footer) = match which {
            Which::Kagan => (super::rail::rooms(self, cx), None),
            Which::Plugins => (plugin_doors(self, cx), Some(manage_door())),
        };
        let width = (self
            .room
            .map_or_else(
                || px(estimated_room(cx)),
                |room| room + px(space(SpaceStep::Sm, cx)),
            )
            .min(px(fixed::SHELF_MAX)))
        .as_f32();
        let sidebar = cx.entity().downgrade();
        let card = cx.new(|cx| Shelf::new(which, doors, footer, width, sidebar, cx));
        let focus = card.read(cx).focus.clone();
        window.focus(&focus, cx);
        self.shelf = Some((which, card));
        cx.notify();
    }

    pub(super) fn close_shelf(
        &mut self,
        focus: FocusReturn,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((which, _)) = self.shelf.take() else {
            return;
        };
        if let FocusReturn::Door = focus
            && let Some(focus) = self.row_focus.get(which.id()).cloned()
        {
            window.focus(&focus, cx);
        }
        cx.notify();
    }

    fn run_door(&mut self, opens: &Opens, selected: bool, cx: &mut Context<Self>) {
        match opens {
            Opens::Usage => self.usage.update(cx, crate::kagan::usage::Usage::toggle),
            Opens::Skills => super::rail::open_skills(cx),
            Opens::Automations => cx.emit(Event::Automations),
            Opens::ManagePlugins => cx.emit(Event::ManagePlugins),
            Opens::Settings => cx.emit(Event::Settings),
            Opens::Surface { open, page } => cx.emit(surface_event(*page, selected, open)),
        }
    }
}

// The room before the first frame measures it: the narrowest the list may be drawn.
fn estimated_room(cx: &App) -> f32 {
    crate::kagan::layout::LEFT_RANGE.0 - 2. * space(SpaceStep::Md, cx)
}
