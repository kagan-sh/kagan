use gpui_kit::Focusable as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Icon, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Bounds, Context, ElementId, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, Pixels, Role, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, div, point, px,
};
use kg_core::Workspace;
use kg_domain::PluginId;

use super::row::Group;
use super::{CONTEXT_SECTIONS, Kagan, OpenSection, pages};
use crate::kagan::controls::note;
use crate::theme::{SpaceStep, ThemeState, TypeScale as _, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

#[derive(Clone, PartialEq, Eq, Default)]
pub(super) enum Category {
    #[default]
    General,
    Appearance,
    Keyboard,
    Installed,
    Updates,
    Plugin(PluginId),
}

impl Category {
    pub(super) fn key(&self) -> String {
        match self {
            Self::General => "general".into(),
            Self::Appearance => "appearance".into(),
            Self::Keyboard => "keyboard".into(),
            Self::Installed => "installed".into(),
            Self::Updates => "updates".into(),
            Self::Plugin(id) => format!("plugin-{}", id.0),
        }
    }
}

#[derive(Clone)]
pub(super) struct Listed {
    section: Category,
    label: SharedString,
    icon: IconName,
}

#[derive(Clone)]
pub(super) enum Entry {
    Category(Listed),
    Result {
        section: Category,
        group: SharedString,
        row: SharedString,
        at: usize,
        title: SharedString,
        section_label: SharedString,
    },
}

const FIXED: [(Category, &str, IconName); 5] = [
    (Category::General, "General", IconName::Settings),
    (Category::Appearance, "Appearance", IconName::Palette),
    (Category::Keyboard, "Keyboard", IconName::Keyboard),
    (Category::Installed, "Installed", IconName::ListTree),
    (Category::Updates, "Updates", IconName::RotateCw),
];

fn listed(cx: &App) -> Vec<Listed> {
    FIXED
        .into_iter()
        .map(|(section, label, icon)| Listed {
            section,
            label: label.into(),
            icon,
        })
        .chain(
            pages::plugin_entries(cx)
                .into_iter()
                .map(|(id, name)| Listed {
                    section: Category::Plugin(id),
                    label: name.into(),
                    icon: IconName::Puzzle,
                }),
        )
        .collect()
}

pub(super) fn entries(kagan: &Kagan, groups: &[Group], cx: &App) -> Vec<Entry> {
    let query = kagan.settings.query.read(cx).value().trim().to_lowercase();
    let listed = listed(cx);
    if query.is_empty() {
        return listed.into_iter().map(Entry::Category).collect();
    }
    // A row found by its title comes before one found by a note or a key, so a page whose name the
    // person typed is not outranked by a note that happens to hold the word.
    let mut out: Vec<(u8, Entry)> = Vec::new();
    for group in groups {
        // The position among this section's groups; settings_activate adds the Questions block.
        let at = groups
            .iter()
            .filter(|item| item.section == group.section)
            .position(|item| item.key == group.key)
            .unwrap_or(0);
        for row in &group.rows {
            let title = if row.title.is_empty() {
                row.note.clone()
            } else {
                row.title.clone()
            };
            if !row.matches(&query) || title.is_empty() {
                continue;
            }
            // A shortcut lives on the Keyboard page, but its action lives on the page that draws
            // the control. The result names that page so the two agree.
            let target = page_of(&row.id, groups).unwrap_or_else(|| Target {
                section: group.section.clone(),
                group: group.key.clone(),
                row: row.id.clone(),
                at,
            });
            let section_label = listed
                .iter()
                .find(|item| item.section == target.section)
                .map_or_default(|item| item.label.clone());
            let rank = u8::from(!title.to_lowercase().contains(&query));
            out.push((
                rank,
                Entry::Result {
                    section: target.section,
                    group: target.group,
                    row: target.row,
                    at: target.at,
                    title,
                    section_label,
                },
            ));
        }
    }
    // A section answers to its own name, and the plugin sections to the "Plugins" heading they
    // sit under in the list.
    for item in &listed {
        let named = item.label.to_lowercase().contains(&query);
        let plugin = matches!(item.section, Category::Plugin(_)) && "plugins".starts_with(&query);
        if named || plugin {
            out.push((1, Entry::Category(item.clone())));
        }
    }
    out.sort_by_key(|(rank, _)| *rank);
    out.into_iter().map(|(_, entry)| entry).collect()
}

// Where a settings command's shortcut row opens: the page that draws its control, the group and
// row to mark there, and the group's position in the page.
struct Target {
    section: Category,
    group: SharedString,
    row: SharedString,
    at: usize,
}

// The NewTheme action belongs to Appearance, not to the Keyboard page's list.
fn page_of(row: &str, groups: &[Group]) -> Option<Target> {
    let (section, group, marked) = match row {
        "setting-row-NewTheme" | "setting-row-OpenThemes" => {
            (Category::Appearance, "appearance", "setting-row-theme")
        }
        "setting-row-CheckForUpdates" => {
            (Category::Updates, "this-copy", "setting-row-update-version")
        }
        _ => return None,
    };
    let at = groups
        .iter()
        .filter(|item| item.section == section)
        .position(|item| item.key == group)?;
    Some(Target {
        section,
        group: SharedString::from(group),
        row: SharedString::from(marked),
        at,
    })
}

// The chosen section stays stored while its plugin is away, so it returns after a reload.
pub(super) fn shown(section: &Category, cx: &App) -> Category {
    if listed(cx).iter().any(|item| item.section == *section) {
        section.clone()
    } else {
        Category::default()
    }
}

// The section the content column shows: the covered one, or, while a search has results, the page
// of the result the list has highlighted.
pub(super) fn preview(kagan: &Kagan, entries: &[Entry], cx: &App) -> Category {
    if kagan.settings.query.read(cx).value().trim().is_empty() {
        return shown(&kagan.settings.section, cx);
    }
    let index = kagan.settings.cursor.min(entries.len().saturating_sub(1));
    match entries.get(index) {
        Some(Entry::Category(item)) => shown(&item.section, cx),
        Some(Entry::Result { section, .. }) => shown(section, cx),
        None => shown(&kagan.settings.section, cx),
    }
}

pub(super) fn label_of(section: &Category, cx: &App) -> SharedString {
    listed(cx)
        .into_iter()
        .find(|item| item.section == *section)
        .map_or_default(|item| item.label)
}

pub(super) fn section_position(section: &Category, cx: &App) -> usize {
    listed(cx)
        .iter()
        .position(|item| item.section == *section)
        .unwrap_or(0)
}

impl Kagan {
    // Both searches go back to empty, and so does the Keyboard page's All | Changed choice: a page
    // never opens on the list the last visit narrowed.
    pub(super) fn forget_searches(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings
            .query
            .update(cx, |query, cx| query.set_value("", window, cx));
        self.settings
            .shortcuts
            .update(cx, |query, cx| query.set_value("", window, cx));
        self.settings.shortcuts_filter.update(cx, |filter, cx| {
            filter.changed = false;
            cx.notify();
        });
    }

    pub(super) fn select_section(
        &mut self,
        section: Category,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings.cursor = section_position(&section, cx);
        self.settings.section = section;
        self.settings.marked = None;
        // A recorder belongs to the Keyboard rows, so another section takes the keys back.
        self.stop_recording();
        self.plugins.index_error = None;
        ThemeState::global(cx).update(cx, ThemeState::end_preview);
        self.forget_searches(window, cx);
        self.settings.scroll.set_offset(point(px(0.), px(0.)));
        cx.notify();
    }

    pub(super) fn settings_activate(
        &mut self,
        entry: Entry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match entry {
            Entry::Category(listed) => self.select_section(listed.section, window, cx),
            Entry::Result {
                section, at, row, ..
            } => {
                // Questions, when it is shown, is child 0 of the content column; the section
                // heading is always next, the Keyboard page's tools follow it, and then groups.
                let questions =
                    usize::from(Workspace::global(cx).read(cx).approvals().next().is_some());
                let tools = usize::from(section == Category::Keyboard);
                self.select_section(section, window, cx);
                self.settings.marked = Some(row.clone());
                let at = at + questions + 1 + tools;
                let kagan = cx.entity();
                window.defer(cx, move |window, cx| {
                    kagan.update(cx, |this, cx| this.reveal_row(&row, at, window, cx));
                });
            }
        }
    }

    // A result's row can sit below the bottom of its group's frame; the group is scrolled to and
    // then the measured row is brought into view. It keeps its mark for a moment, so the jump is
    // seen and then the page is itself again.
    fn reveal_row(
        &mut self,
        row: &SharedString,
        at: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let scroll = &self.settings.scroll;
        let view = scroll.bounds();
        let row_bottom = crate::ui_registry::bounds(window, row).map(|row| row.bottom());
        let group_top = scroll.bounds_for_item(at).map(|group| group.top());
        if let (Some(group_top), Some(row_bottom)) = (group_top, row_bottom) {
            // The group's top goes to the view's top; when the row still hangs past the bottom,
            // the view scrolls that far further.
            let room = px(space(SpaceStep::Sm, cx));
            let over = (row_bottom - group_top - view.size.height + room).max(px(0.));
            self.scroll_to(view.top() - group_top - over, cx);
        }
        let marked = row.clone();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(MARK).await;
            _ = this.update(cx, |this, cx| {
                if this.settings.marked.as_ref() == Some(&marked) {
                    this.settings.marked = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    // The content's top goes to `y`, within the range the page can scroll.
    fn scroll_to(&self, y: Pixels, cx: &mut Context<Self>) {
        let scroll = &self.settings.scroll;
        scroll.set_offset(point(
            scroll.offset().x,
            y.clamp(-scroll.max_offset().y, px(0.)),
        ));
        cx.notify();
    }

    // Tab can land on a control below the fold, where the person sees no ring and no caret. The
    // control the keyboard reached is brought in with the same 8-point room a search result gets.
    // A row's control can be shorter than the row and its note can hang below the line the id
    // names, so the whole row is what comes into view, never the control alone.
    pub(super) fn reveal_focus(&self, window: &Window, cx: &mut Context<Self>) {
        let Some(focus) = window.focused(cx) else {
            return;
        };
        let Some(control) =
            row_bounds(window, &focus).or_else(|| crate::ui_registry::focused_bounds(window, cx))
        else {
            return;
        };
        let scroll = &self.settings.scroll;
        let view = scroll.bounds();
        // The section list and the header sit beside or above the page, so they never scroll it.
        if view.size.height <= px(0.)
            || control.left() < view.left()
            || control.right() > view.right()
        {
            return;
        }
        let room = px(space(SpaceStep::Sm, cx));
        let current = scroll.offset();
        let y = if control.bottom() + room > view.bottom() {
            current.y - (control.bottom() + room - view.bottom())
        } else if control.top() - room < view.top() {
            current.y + (view.top() - (control.top() - room))
        } else {
            return;
        };
        self.scroll_to(y, cx);
    }
}

// The settings row a control sits in, its note included. A key row's note is drawn under the
// line the row's id names, so the note is measured beside the line rather than inside it.
fn row_bounds(window: &Window, focus: &gpui_kit::FocusHandle) -> Option<Bounds<Pixels>> {
    let element = crate::ui_registry::snapshots(window)
        .into_iter()
        .find(|element| element.focus.as_ref() == Some(focus))?;
    let row = element.path.iter().rev().find_map(|id| match id {
        ElementId::Name(name) if name.starts_with("setting-row-") => Some(name.clone()),
        _ => None,
    })?;
    let mut bounds = crate::ui_registry::bounds(window, &row)?;
    if let Some(note) = crate::ui_registry::bounds(window, &format!("{row}-note")) {
        bounds = bounds.union(&note);
    }
    Some(bounds)
}

// How long a search result's row keeps its mark after the page jumps to it.
const MARK: std::time::Duration = std::time::Duration::from_secs(2);

fn list_rows(
    kagan: &Kagan,
    entries: &[Entry],
    ring: bool,
    cursor: usize,
    cx: &mut Context<Kagan>,
) -> Vec<AnyElement> {
    let chosen = shown(&kagan.settings.section, cx);
    let first_plugin = entries.iter().position(
        |entry| matches!(entry, Entry::Category(item) if matches!(item.section, Category::Plugin(_))),
    );
    let searching = !kagan.settings.query.read(cx).value().trim().is_empty();
    let mut rows: Vec<AnyElement> = Vec::new();
    if searching && entries.is_empty() {
        rows.push(note(
            "settings-search-none",
            "No settings match.",
            cx.theme().muted_foreground,
            cx,
        ));
    }
    for (index, entry) in entries.iter().enumerate() {
        if first_plugin == Some(index) {
            rows.push(
                div()
                    .px(px(space(SpaceStep::Sm, cx)))
                    .pt(px(space(SpaceStep::Md, cx)))
                    .type_caption(cx)
                    .font_semibold()
                    .text_color(cx.theme().muted_foreground)
                    .child("Plugins")
                    .into_any_element(),
            );
        }
        let selected = matches!(entry, Entry::Category(item) if item.section == chosen);
        rows.push(row(index, entry, selected, ring && index == cursor, cx));
    }
    rows
}

pub(super) fn sidebar(
    kagan: &Kagan,
    entries: &[Entry],
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> AnyElement {
    let focus = kagan.settings.list.clone();
    let typing = kagan
        .settings
        .query
        .read(cx)
        .focus_handle(cx)
        .is_focused(window)
        && !kagan.settings.query.read(cx).value().trim().is_empty();
    // The ring is for keyboard focus only, so a mouse click leaves no ring behind.
    let ring = (focus.is_focused(window) || typing) && window.last_input_was_keyboard();
    let len = entries.len();
    let cursor = kagan.settings.cursor.min(len.saturating_sub(1));
    let open = entries.get(cursor).cloned();
    let rows = list_rows(kagan, entries, ring, cursor, cx);
    let line = cx.theme().border;
    // The scrolling part is inside the list, so the list keeps its id and its role.
    let list = v_flex()
        .id("settings-sections")
        .track_focus(&focus)
        .ui_observe_as(Facts {
            role: Role::List,
            focus: Some(focus.clone()),
            ..Facts::button("Settings sections")
        })
        .flex_1()
        .min_h_0()
        .w_full()
        .child(
            v_flex()
                .id("settings-section-rows")
                .size_full()
                .gap(px(crate::design::fixed::GAP_TIGHT))
                .overflow_y_scrollbar()
                .children(rows),
        );
    div()
        .w(px(crate::design::geometry::forms::SETTINGS_SIDEBAR_WIDTH))
        .flex_shrink_0()
        .h_full()
        .pl(px(space(SpaceStep::Xl, cx)))
        .pr(px(space(SpaceStep::Sm, cx)))
        .py(px(space(SpaceStep::Sm, cx)))
        .border_r_1()
        .border_color(line)
        .child(
            v_flex()
                .size_full()
                .gap(px(space(SpaceStep::Sm, cx)))
                .key_context(CONTEXT_SECTIONS)
                .capture_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                    // Captured before the search box, which would otherwise take Up and Down itself.
                    let bottom = len.saturating_sub(1);
                    let target = match event.keystroke.key.as_str() {
                        "down" => (cursor + 1).min(bottom),
                        "up" => cursor.saturating_sub(1),
                        _ => return,
                    };
                    if event.keystroke.modifiers.modified() {
                        return;
                    }
                    this.settings.cursor = target;
                    cx.stop_propagation();
                    cx.notify();
                }))
                .on_action(cx.listener(move |this, _: &OpenSection, window, cx| {
                    if let Some(entry) = open.clone() {
                        this.settings_activate(entry, window, cx);
                    }
                }))
                .child(crate::design::search_field(
                    "settings-search",
                    "Search settings",
                    &kagan.settings.query,
                    window,
                    cx,
                ))
                .child(list),
        )
        .into_any_element()
}

fn row(
    index: usize,
    entry: &Entry,
    selected: bool,
    focused_here: bool,
    cx: &mut Context<Kagan>,
) -> AnyElement {
    let (ring, radius) = (cx.theme().ring, cx.theme().radius);
    let (hover, muted) = (cx.theme().muted, cx.theme().muted_foreground);
    let (id, label, content) = match entry {
        Entry::Category(item) => (
            format!("settings-section-{}", item.section.key()),
            item.label.clone(),
            h_flex()
                .w_full()
                .gap(px(space(SpaceStep::Sm, cx)))
                .px(px(space(SpaceStep::Sm, cx)))
                .py(px(space(SpaceStep::Xs, cx)))
                .items_center()
                .child(Icon::new(item.icon))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .type_body(cx)
                        .child(item.label.clone()),
                )
                .into_any_element(),
        ),
        Entry::Result {
            group,
            title,
            section_label,
            ..
        } => (
            format!("settings-result-{group}-{index}"),
            title.clone(),
            v_flex()
                .min_w_0()
                .px(px(space(SpaceStep::Sm, cx)))
                .py(px(space(SpaceStep::Xs, cx)))
                .child(div().truncate().type_body(cx).child(title.clone()))
                .child(
                    div()
                        .truncate()
                        .type_caption(cx)
                        .text_color(muted)
                        .child(section_label.clone()),
                )
                .into_any_element(),
        ),
    };
    let activate = entry.clone();
    div()
        .id(ElementId::Name(id.into()))
        .ui_observe_as(Facts {
            selected: Some(selected),
            ..Facts::button(label.clone())
        })
        .role(Role::Button)
        .aria_label(label)
        .w_full()
        .rounded(radius)
        .cursor_pointer()
        .when(selected, |row| {
            row.bg(cx.theme().secondary)
                .text_color(cx.theme().foreground)
        })
        .when(!selected, |row| row.hover(|row| row.bg(hover)))
        .border_1()
        .border_color(if focused_here {
            ring
        } else {
            cx.theme().transparent
        })
        .on_click(cx.listener(move |this, _, window, cx| {
            this.settings_activate(activate.clone(), window, cx);
        }))
        .child(content)
        .into_any_element()
}
