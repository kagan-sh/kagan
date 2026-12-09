use std::collections::{BTreeMap, BTreeSet};

use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use kg_domain::{ProjectId, Thread, ThreadId};

use crate::theme::{SpaceStep, TypeScale as _, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

use super::marks::parent_suffixes;
use super::options;
use super::rail::foot;
use super::rows::{project_line, row_line};
use super::{Kind, Row, Shows, Sidebar};
use crate::design::{IconButton, Row as DesignRow};

/// The host's own lines in the list: the needs banner and the activity foot.
pub(in crate::kagan) struct Shell {
    pub(in crate::kagan) banner: Option<AnyElement>,
    pub(in crate::kagan) activity: Option<AnyElement>,
}

pub(in crate::kagan) fn list(
    sidebar: &mut Sidebar,
    shows: &Shows,
    threads: Option<AnyElement>,
    tool: Option<AnyElement>,
    shell: Shell,
    window: &mut Window,
    cx: &mut Context<Sidebar>,
) -> AnyElement {
    sidebar.row_order.clear();
    sidebar.shown = Some(shows.clone());
    let rows = sidebar_rows(sidebar, shows, cx);
    sidebar.reveal_selected(&rows);
    let thread_scroll = sidebar.thread_scroll.clone();
    let lines = thread_lines(&rows, sidebar, window, cx);
    v_flex()
        .id("sidebar-pane")
        .track_focus(sidebar.focus())
        .size_full()
        .ui_observe_as(Facts {
            role: gpui_kit::Role::List,
            focus: Some(sidebar.focus().clone()),
            ..Facts::button("Threads")
        })
        .child(
            v_flex()
                .id("sidebar")
                .size_full()
                .overflow_hidden()
                .bg(crate::design::sky(cx))
                .text_color(cx.theme().sidebar_foreground)
                .pt(px(space(SpaceStep::Sm, cx)))
                .px(px(space(SpaceStep::Md, cx)))
                .child(top_row(sidebar, window, cx))
                .children(shell.banner)
                .child(
                    v_flex()
                        .id("sidebar-split")
                        .flex_1()
                        .min_h_0()
                        .overflow_hidden()
                        .child(threads.unwrap_or_else(|| {
                            crate::design::scroll_port(
                                "threads-scroll",
                                "threads-rows",
                                "threads-scrollbar",
                                lines,
                                &thread_scroll,
                                cx,
                            )
                            .into_any_element()
                        })),
                )
                .when_some(tool, |sidebar, tool| {
                    sidebar.child(
                        div()
                            .id("plugin-tool-body")
                            .ui_container()
                            .flex_1()
                            .min_h_0()
                            .p(px(space(SpaceStep::Md, cx)))
                            .child(tool),
                    )
                })
                .child(tail(sidebar, window, cx))
                .child(foot(sidebar, shell.activity, window, cx)),
        )
        .into_any_element()
}

// New thread, the search and the list's own doors sit at the row's right, under the traffic lights.
fn top_row(
    sidebar: &Sidebar,
    window: &mut Window,
    cx: &mut Context<Sidebar>,
) -> impl IntoElement + use<> {
    let new_tip = crate::kagan::controls::tip("New thread", &crate::kagan::NewThread, cx);
    let hide_tip = crate::kagan::controls::tip("Hide list", &crate::kagan::ToggleSidebar, cx);
    let search_tip =
        crate::kagan::controls::tip("Search threads", &crate::kagan::commands::SearchThreads, cx);
    let hide_focus = crate::kagan::tab_stop(window, cx, "hide-list-focus");
    h_flex()
        .id("sidebar-top")
        .w_full()
        .flex_none()
        .items_center()
        .gap(px(space(SpaceStep::Xs, cx)))
        .pb(px(space(SpaceStep::Sm, cx)))
        .child(
            div()
                .id("sidebar-top-drag")
                .flex_1()
                .h(px(space(SpaceStep::Sm, cx))),
        )
        .child(
            div()
                .id("sidebar-new-thread")
                .ui_observe_as(Facts::button("New thread"))
                .track_focus(&crate::kagan::tab_stop(window, cx, "new-thread-focus"))
                .key_context("SidebarRow")
                .on_action(cx.listener(|_, _: &super::ActivateRow, window, cx| {
                    window.dispatch_action(Box::new(crate::kagan::NewThread), cx);
                }))
                .on_click(|_, window, cx| {
                    window.dispatch_action(Box::new(crate::kagan::NewThread), cx);
                })
                .child(
                    IconButton::new("sidebar-new-thread-button", IconName::Plus, "New thread")
                        .tooltip(new_tip)
                        .tab_stop(false),
                ),
        )
        .child(
            div()
                .id("sidebar-search")
                .ui_observe_as(Facts::button("Search threads"))
                .track_focus(&crate::kagan::tab_stop(window, cx, "search-threads-focus"))
                .key_context("SidebarRow")
                .on_action(cx.listener(|_, _: &super::ActivateRow, window, cx| {
                    window.dispatch_action(Box::new(crate::kagan::commands::SearchThreads), cx);
                }))
                .on_click(|_, window, cx| {
                    window.dispatch_action(Box::new(crate::kagan::commands::SearchThreads), cx);
                })
                .child(
                    IconButton::new("sidebar-search-button", IconName::Search, "Search threads")
                        .tooltip(search_tip)
                        .tab_stop(false),
                ),
        )
        .child(super::menu::button(sidebar, cx))
        .child(
            div()
                .id("left-sidebar-toggle")
                .ui_observe_as(Facts {
                    value: Some("shown".into()),
                    focus: Some(hide_focus.clone()),
                    ..Facts::button("Hide list")
                })
                .track_focus(&hide_focus)
                .key_context("SidebarRow")
                .on_action(cx.listener(|_, _: &super::ActivateRow, window, cx| {
                    window.dispatch_action(Box::new(crate::kagan::ToggleSidebar), cx);
                }))
                .on_click(|_, window, cx| {
                    window.dispatch_action(Box::new(crate::kagan::ToggleSidebar), cx);
                })
                .child(
                    IconButton::new(
                        "left-sidebar-toggle-button",
                        IconName::PanelLeft,
                        "Hide list",
                    )
                    .tooltip(hide_tip)
                    .selected(true)
                    .focus(&hide_focus)
                    .tab_stop(false),
                ),
        )
}

// The list's own doors are its last rows: where archived threads went, and where the list grows.
fn tail(sidebar: &mut Sidebar, window: &mut Window, cx: &mut Context<Sidebar>) -> AnyElement {
    let archived = (sidebar.archived > 0).then(|| archived_row(sidebar, window, cx));
    v_flex()
        .id("sidebar-tail")
        .w_full()
        .flex_shrink_0()
        .pt(px(space(SpaceStep::Xs, cx)))
        .children(archived)
        .child(add_project_row(sidebar, window, cx))
        .into_any_element()
}

fn archived_row(
    sidebar: &mut Sidebar,
    window: &mut Window,
    cx: &mut Context<Sidebar>,
) -> AnyElement {
    let focus = crate::kagan::tab_stop(window, cx, "archived-focus");
    sidebar.add_row("archived".to_owned(), focus.clone());
    let count = sidebar.archived.to_string();
    let title = h_flex()
        .w_full()
        .items_center()
        .gap(px(space(SpaceStep::Sm, cx)))
        .child(div().flex_1().min_w_0().text_ellipsis().child("Archived"))
        .child(
            div()
                .flex_shrink_0()
                .font_family(cx.theme().mono_font_family.clone())
                .type_caption(cx)
                .text_color(cx.theme().muted_foreground)
                .child(count.clone()),
        );
    let face = DesignRow::new("archived-row", title)
        .leading(Icon::new(IconName::Archive).small())
        .build(cx);
    div()
        .id("archived")
        .flex_shrink_0()
        .w_full()
        .key_context("SidebarRow")
        .track_focus(&focus)
        .rounded(px(crate::theme::radius(cx)))
        .focus_visible(|row| row.border_1().border_color(cx.theme().ring))
        .ui_observe_as(Facts {
            value: Some(count.into()),
            focus: Some(focus),
            ..Facts::button("Archived")
        })
        .on_action(cx.listener(|_, _: &super::ActivateRow, _, cx| cx.emit(super::Event::Archived)))
        .on_action(cx.listener(|_, _: &super::EnterRow, _, cx| cx.emit(super::Event::Archived)))
        .on_click(cx.listener(|_, _, _, cx| cx.emit(super::Event::Archived)))
        .child(face)
        .into_any_element()
}

fn add_project_row(
    sidebar: &mut Sidebar,
    window: &mut Window,
    cx: &mut Context<Sidebar>,
) -> AnyElement {
    let focus = crate::kagan::tab_stop(window, cx, "add-project-focus");
    sidebar.add_row("add-project".to_owned(), focus.clone());
    let title = div()
        .w_full()
        .min_w_0()
        .text_ellipsis()
        .child("Add project");
    let face = DesignRow::new("add-project-row", title)
        .leading(Icon::new(IconName::Plus).small())
        .build(cx);
    div()
        .id("add-project")
        .flex_shrink_0()
        .w_full()
        .key_context("SidebarRow")
        .track_focus(&focus)
        .rounded(px(crate::theme::radius(cx)))
        .focus_visible(|row| row.border_1().border_color(cx.theme().ring))
        .ui_observe_as(Facts {
            focus: Some(focus),
            ..Facts::button("Add project")
        })
        .on_action(cx.listener(|_, _: &super::ActivateRow, window, cx| {
            window.dispatch_action(Box::new(crate::kagan::AddProject), cx);
        }))
        .on_action(cx.listener(|_, _: &super::EnterRow, window, cx| {
            window.dispatch_action(Box::new(crate::kagan::AddProject), cx);
        }))
        .on_click(|_, window, cx| {
            window.dispatch_action(Box::new(crate::kagan::AddProject), cx);
        })
        .child(face)
        .into_any_element()
}

fn thread_lines(
    rows: &[Row],
    sidebar: &mut Sidebar,
    window: &mut Window,
    cx: &mut Context<Sidebar>,
) -> Vec<AnyElement> {
    let mut projects = 0;
    rows.iter()
        .map(|row| match &row.kind {
            Kind::Project { id, open, .. } => {
                let line = project_line(row, sidebar, id, *open, window, cx);
                projects += 1;
                if projects > 1 {
                    div()
                        .pt(px(space(SpaceStep::Sm, cx)))
                        .child(line)
                        .into_any_element()
                } else {
                    line
                }
            }
            Kind::Thread { .. } => row_line(row, sidebar, true, window, cx).into_any_element(),
        })
        .collect()
}

pub(super) fn thread_scroll_index(row_order: &[String], id: &str) -> Option<usize> {
    if !(id.starts_with(super::THREAD_ROW) || id.starts_with(super::PROJECT_ROW)) {
        return None;
    }
    row_order.iter().position(|row| row == id)
}

struct Scope<'a> {
    sidebar: &'a Sidebar,
    cx: &'a App,
    shown: Option<ThreadId>,
}

pub(super) fn sidebar_rows(sidebar: &Sidebar, shows: &Shows, cx: &App) -> Vec<Row> {
    let listing = &sidebar.listing;
    let suffixes = parent_suffixes(&listing.projects);
    let on_screen = if shows.page.is_some() || shows.pages.archived {
        None
    } else {
        shows.thread.clone()
    };
    let scope = Scope {
        sidebar,
        cx,
        shown: on_screen,
    };
    let mut rows = Vec::new();
    for project in &listing.projects {
        let mut threads: Vec<&Thread> = listing
            .threads
            .iter()
            .filter(|thread| thread.archived_at.is_none() && thread.project_id == project.id)
            .collect();
        let kept =
            sidebar.chosen() == Some(&project.id) || shows.project.as_ref() == Some(&project.id);
        if threads.is_empty() && sidebar.options.hide_empty_projects && !kept {
            continue;
        }
        let open = !sidebar.closed.contains(&project.id);
        let suffix = suffixes.get(&project.id).cloned();
        let label = match &suffix {
            Some(suffix) => format!("{} · {suffix}", project.name),
            None => project.name.clone(),
        };
        rows.push(Row {
            kind: Kind::Project {
                id: project.id.clone(),
                name: project.name.clone().into(),
                path: project.path.clone(),
                open,
                kind: project.kind,
            },
            label: label.into(),
            detail: suffix.map(SharedString::from),
            selected: project_selected(sidebar, shows, &project.id),
            open: false,
        });
        if !open {
            continue;
        }
        options::sort_threads(&mut threads, sidebar.options);
        let ids: BTreeSet<_> = threads.iter().map(|thread| &thread.id).collect();
        let mut children: BTreeMap<&ThreadId, Vec<&Thread>> = BTreeMap::new();
        for &thread in &threads {
            if let Some(parent) = &thread.parent_thread_id {
                children.entry(parent).or_default().push(thread);
            }
        }
        let mut visited = BTreeSet::new();
        for thread in &threads {
            if thread
                .parent_thread_id
                .as_ref()
                .is_none_or(|parent| !ids.contains(parent))
            {
                append_thread(&mut rows, thread, &children, &mut visited, 0, &scope);
            }
        }
        for thread in &threads {
            if !visited.contains(&thread.id) {
                append_thread(&mut rows, thread, &children, &mut visited, 0, &scope);
            }
        }
    }
    rows
}

fn append_thread(
    rows: &mut Vec<Row>,
    thread: &Thread,
    children_of: &BTreeMap<&ThreadId, Vec<&Thread>>,
    visited: &mut BTreeSet<ThreadId>,
    depth: u16,
    scope: &Scope,
) {
    if !visited.insert(thread.id.clone()) {
        return;
    }
    let children = children_of.contains_key(&thread.id);
    let expanded = !scope.sidebar.closed_threads.contains(&thread.id);
    rows.push(Row {
        kind: Kind::Thread {
            id: thread.id.clone(),
            tone: crate::kagan::attention::global(scope.cx)
                .read(scope.cx)
                .tone(thread, scope.cx),
            pinned: thread.pinned,
            muted: thread.notify == kg_domain::ThreadNotify::Muted,
            depth,
            children,
            expanded,
            agent: kg_domain::agent_mark(&thread.provider),
            link: thread.link,
        },
        label: thread.title.clone().into(),
        detail: None,
        selected: scope.shown.as_ref() == Some(&thread.id),
        open: false,
    });
    for &child in children_of.get(&thread.id).into_iter().flatten() {
        if expanded {
            append_thread(rows, child, children_of, visited, depth + 1, scope);
        } else {
            mark_descendants(child, children_of, visited);
        }
    }
}

fn mark_descendants(
    thread: &Thread,
    children_of: &BTreeMap<&ThreadId, Vec<&Thread>>,
    visited: &mut BTreeSet<ThreadId>,
) {
    if !visited.insert(thread.id.clone()) {
        return;
    }
    for &child in children_of.get(&thread.id).into_iter().flatten() {
        mark_descendants(child, children_of, visited);
    }
}

fn project_selected(sidebar: &Sidebar, shows: &Shows, id: &ProjectId) -> bool {
    if shows.page.is_some() || shows.pages.archived || shows.thread.is_some() {
        return false;
    }
    sidebar.chosen() == Some(id)
}
