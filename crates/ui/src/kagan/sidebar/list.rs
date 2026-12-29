use crate::kagan::commands::state::SearchThreads;
use crate::kagan::sidebar::state::{
    ActivateRow, EnterRow, FocusNextRow, FocusPreviousRow, Kind, Layout, Row, Shows, Sidebar, Span,
};
use std::ops::Range;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::{Icon, IconName, Sizable as _, h_flex, v_flex};

use crate::theme::{FOCUS_WIDTH, SpaceStep, TypeScale as _, control_height, row_height, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

use super::rail::foot;
use super::rows::{project_line, row_identity, row_line};
use crate::design::{IconButton, fixed};

pub(in crate::kagan) struct Shell {
    pub(in crate::kagan) banner: Option<AnyElement>,
    pub(in crate::kagan) activity: Option<AnyElement>,
    pub(in crate::kagan) footer: Option<AnyElement>,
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
    sidebar.tail_order.clear();
    sidebar.shown = Some(shows.clone());
    let rows = super::cache::rows_and_layout(sidebar, shows, window, cx);
    let view = sidebar.view(window);
    sidebar.reveal_selected(&rows, view);
    let visible = sidebar.layout.window(sidebar.scrolled(), view);
    let thread_scroll = sidebar.thread_scroll.clone();
    let lines = thread_lines(&rows, visible, sidebar, window, cx);
    let tail = tail(sidebar, window, cx);
    let shelf_open = sidebar.shelf.is_some();
    v_flex()
        .id("sidebar-pane")
        .track_focus(sidebar.focus())
        .when(!shelf_open, |pane| {
            pane.on_action(cx.listener(|this, _: &FocusPreviousRow, window, cx| {
                if this.holds_focus(window, cx) {
                    this.focus_row(false, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &FocusNextRow, window, cx| {
                if this.holds_focus(window, cx) {
                    this.focus_row(true, window, cx);
                }
            }))
        })
        .size_full()
        // The column holds the list and its own navigation: the threads are the list inside it,
        // and the foot is a toolbar beside them.
        .ui_report_as(Facts {
            role: Role::Group,
            focus: Some(sidebar.focus().clone()),
            ..Facts::button("Threads")
        })
        .role(Role::Group)
        .child(
            v_flex()
                .id("sidebar")
                .size_full()
                .overflow_hidden()
                .bg(crate::design::sky(cx))
                .text_color(cx.theme().sidebar_foreground)
                .pt(px(space(SpaceStep::Sm, cx)))
                .px(px(space(SpaceStep::Md, cx)))
                .pb(px(space(SpaceStep::Sm, cx)))
                .child(top_row(sidebar, window, cx))
                .children(shell.banner)
                .child(
                    v_flex()
                        .id("sidebar-split")
                        .flex_1()
                        .min_h_0()
                        .overflow_hidden()
                        .child(
                            div()
                                .id("sidebar-threads")
                                .flex_1()
                                .min_h_0()
                                // A landmark, not a stop: the column holds the keyboard, and the
                                // rows are its stops.
                                .ui_report_as(Facts {
                                    role: Role::List,
                                    ..Facts::button("Threads")
                                })
                                .role(Role::List)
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
                        .child(tail),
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
                .child(
                    div()
                        .id("sidebar-nav-landmark")
                        .ui_report_as(Facts {
                            role: Role::Toolbar,
                            ..Facts::button("Navigation")
                        })
                        .role(Role::Toolbar)
                        .child(foot(sidebar, shell.activity, shell.footer, window, cx)),
                ),
        )
        .into_any_element()
}

// New thread, the search and the list's own doors sit at the row's right, on the page header's
// one 36-point line so the doors mirror across it.
fn top_row(
    sidebar: &Sidebar,
    window: &mut Window,
    cx: &mut Context<Sidebar>,
) -> impl IntoElement + use<> {
    let new_tip = crate::kagan::controls::tip("New thread", &crate::kagan::actions::NewThread, cx);
    let search_tip = crate::kagan::controls::tip("Search threads", &SearchThreads, cx);
    h_flex()
        .id("sidebar-top")
        .w_full()
        .flex_none()
        .h(px(fixed::HEADER_HEIGHT))
        .items_center()
        .gap(px(space(SpaceStep::Xs, cx)))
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
                .track_focus(&crate::design::tab_stop(window, cx, "new-thread-focus"))
                .key_context("SidebarRow")
                .on_action(cx.listener(|_, _: &ActivateRow, window, cx| {
                    window.dispatch_action(Box::new(crate::kagan::actions::NewThread), cx);
                }))
                .on_action(cx.listener(|_, _: &EnterRow, window, cx| {
                    window.dispatch_action(Box::new(crate::kagan::actions::NewThread), cx);
                }))
                .on_click(|_, window, cx| {
                    window.dispatch_action(Box::new(crate::kagan::actions::NewThread), cx);
                })
                .child(
                    IconButton::new("sidebar-new-thread-button", IconName::Plus, "New thread")
                        .tooltip(new_tip)
                        .skip_tab(),
                ),
        )
        .child(
            div()
                .id("sidebar-search")
                .ui_observe_as(Facts::button("Search threads"))
                .track_focus(&crate::design::tab_stop(window, cx, "search-threads-focus"))
                .key_context("SidebarRow")
                .on_action(cx.listener(|_, _: &ActivateRow, window, cx| {
                    window.dispatch_action(Box::new(SearchThreads), cx);
                }))
                .on_action(cx.listener(|_, _: &EnterRow, window, cx| {
                    window.dispatch_action(Box::new(SearchThreads), cx);
                }))
                .on_click(|_, window, cx| {
                    window.dispatch_action(Box::new(SearchThreads), cx);
                })
                .child(
                    IconButton::new("sidebar-search-button", IconName::Search, "Search threads")
                        .tooltip(search_tip)
                        .skip_tab(),
                ),
        )
        .child(super::menu::button(sidebar, cx))
}

impl Span {
    pub(super) fn end(self) -> f32 {
        self.top + self.gap + self.height
    }
}

impl Layout {
    pub(super) fn new(rows: &[Row], cx: &App) -> Self {
        let mut top = 0.;
        let mut projects = 0;
        let mut laid = Vec::with_capacity(rows.len());
        for row in rows {
            let (gap, height) = match &row.kind {
                Kind::Project { .. } => {
                    let gap = if projects > 0 {
                        space(SpaceStep::Sm, cx)
                    } else {
                        0.
                    };
                    projects += 1;
                    (gap, control_height(cx))
                }
                Kind::Thread { .. } => (0., crate::kagan::layout::presets::thread_row_height(cx)),
            };
            laid.push((row_identity(&row.kind), Span { top, gap, height }));
            top += gap + height;
        }
        Self {
            rows: laid,
            total: top,
        }
    }

    pub(super) fn ids(&self) -> impl Iterator<Item = &str> {
        self.rows.iter().map(|(id, _)| id.as_str())
    }

    pub(super) fn index(&self, id: &str) -> Option<usize> {
        self.rows.iter().position(|(row, _)| row == id)
    }

    pub(super) fn span(&self, index: usize) -> Option<Span> {
        self.rows.get(index).map(|(_, span)| *span)
    }

    pub(super) fn total(&self) -> f32 {
        self.total
    }

    // The rows a list `view` points tall shows with `offset` points above it.
    fn window(&self, offset: f32, view: f32) -> Range<usize> {
        let bottom = offset + view;
        let start = self.rows.partition_point(|(_, span)| span.end() <= offset);
        let shown = self.rows[start..].partition_point(|(_, span)| span.top < bottom);
        let start = start.saturating_sub(fixed::LIST_OVERSCAN);
        start..(start + shown + 2 * fixed::LIST_OVERSCAN).min(self.rows.len())
    }
}

// The list's own tail: where the list grows.
fn tail(sidebar: &mut Sidebar, window: &mut Window, cx: &mut Context<Sidebar>) -> AnyElement {
    v_flex()
        .id("sidebar-tail")
        .w_full()
        .flex_shrink_0()
        .pt(px(space(SpaceStep::Xs, cx)))
        .pb(px(space(SpaceStep::Xs, cx)))
        .child(add_project_row(sidebar, window, cx))
        .into_any_element()
}

fn add_project_row(
    sidebar: &mut Sidebar,
    window: &mut Window,
    cx: &mut Context<Sidebar>,
) -> AnyElement {
    let focus = crate::design::tab_stop(window, cx, "add-project-focus");
    sidebar.add_tail_row("add-project".to_owned(), focus.clone());
    let muted = cx.theme().muted_foreground;
    let fg = cx.theme().foreground;
    let hover = cx.theme().list_hover;
    let face = h_flex()
        .id("add-project-row")
        .w_full()
        .h_full()
        .px(px(space(SpaceStep::Sm, cx) - FOCUS_WIDTH))
        .gap(px(space(SpaceStep::Sm, cx)))
        .items_center()
        .rounded(px(crate::theme::radius(cx)))
        .text_color(muted)
        .hover(move |row| row.bg(hover).text_color(fg))
        .child(Icon::new(kg_kit::icons::IconName::Plus).small())
        .child(
            div()
                .flex_1()
                .min_w_0()
                .type_body(cx)
                .text_ellipsis()
                .child("Add project"),
        );
    div()
        .id("add-project")
        .flex_shrink_0()
        .w_full()
        .h(px(row_height(cx)))
        .key_context("SidebarRow")
        .track_focus(&focus)
        .rounded(px(crate::theme::radius(cx)))
        .border(px(FOCUS_WIDTH))
        .border_color(cx.theme().transparent)
        .focus_visible(|row| row.border_color(cx.theme().ring))
        .ui_observe_as(Facts {
            focus: Some(focus),
            ..Facts::button("Add project")
        })
        .on_action(cx.listener(|_, _: &ActivateRow, window, cx| {
            window.dispatch_action(Box::new(crate::kagan::actions::AddProject), cx);
        }))
        .on_action(cx.listener(|_, _: &EnterRow, window, cx| {
            window.dispatch_action(Box::new(crate::kagan::actions::AddProject), cx);
        }))
        .on_click(|_, window, cx| {
            window.dispatch_action(Box::new(crate::kagan::actions::AddProject), cx);
        })
        .child(face)
        .into_any_element()
}

fn thread_lines(
    rows: &[Row],
    visible: Range<usize>,
    sidebar: &mut Sidebar,
    window: &mut Window,
    cx: &mut Context<Sidebar>,
) -> Vec<AnyElement> {
    let Some(first) = sidebar.layout.span(visible.start) else {
        return Vec::new();
    };
    let mut lines = Vec::with_capacity(visible.len() + 2);
    if first.top > 0. {
        lines.push(filler(first.top));
    }
    let mut end = first.top;
    for (index, row) in (visible.start..visible.end).zip(rows[visible].iter()) {
        let span = sidebar.layout.span(index);
        let line = match &row.kind {
            Kind::Project { id, open, .. } => project_line(row, sidebar, id, *open, window, cx),
            Kind::Thread { .. } => row_line(row, sidebar, true, window, cx),
        };
        let gap = span.map_or(0., |span| span.gap);
        // The row's blank line is its own, so a row drawn alone keeps the list's spacing.
        lines.push(if gap > 0. {
            div().pt(px(gap)).child(line).into_any_element()
        } else {
            line
        });
        end = span.map_or(end, Span::end);
    }
    let total = sidebar.layout.total();
    if end < total {
        lines.push(filler(total - end));
    }
    lines
}

// The blank line over or under the rows a frame draws, holding their place in the scroll.
fn filler(height: f32) -> AnyElement {
    div().h(px(height)).flex_shrink_0().into_any_element()
}
