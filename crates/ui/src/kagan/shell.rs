//! The window's own frame: one lifted page beside the list, and the drag strip over the sky.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::{IconName, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::screen::Center;
use super::{Kagan, Shown, ToggleRightSidebar};
use crate::design::{self, SpaceScale as _, TypeScale as _, radius, space};
use crate::theme::SpaceStep;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;
use kg_core::Workspace;
use kg_domain::{EnvironmentProvider, Thread};

impl Kagan {
    /// The header of the one lifted page, for the thread or chat it shows. A page draws its own.
    pub(super) fn page_header(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        self.header_first = None;
        let id = match self.screen.current() {
            Center::Work(Shown::Thread(view)) => Some(view.read(cx).thread().clone()),
            Center::Work(Shown::Chat(view)) => Some(view.read(cx).thread().clone()),
            Center::Work(_) => None,
            _ => return None,
        };
        let thread = id
            .and_then(|id| self.record(&id, cx).cloned())
            .filter(|_| self.thread_visible(cx));
        let project = thread
            .as_ref()
            .and_then(|thread| self.sidebar.read(cx).project(&thread.project_id))
            .map(|project| project.name.clone());
        let place = match (
            project,
            thread.as_ref().and_then(|thread| place_words(thread, cx)),
        ) {
            (Some(project), Some(words)) => Some(format!("{project} · {words}")),
            (project, words) => project.or(words),
        };
        let revealed = self.header_revealed(window, cx);
        let heading = h_flex()
            .id("thread-heading")
            .ui_container()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap_sm(cx)
            .when_some(thread.as_ref(), |row, thread| {
                row.child(div().min_w_0().child(self.title_line(thread, cx)))
            })
            .when_some(place, |row, place| {
                row.child(
                    div()
                        .id("thread-place")
                        .ui_observe_as(Facts::label("Place", place.clone()))
                        .min_w_0()
                        .text_ellipsis()
                        .type_caption(cx)
                        .text_color(cx.theme().muted_foreground)
                        .child(place),
                )
            });
        let changed = self.changed_files(cx);
        if let Some(thread) = thread.as_ref() {
            let first = if thread.archived_at.is_some() {
                super::tab_stop(window, cx, "restore-focus")
            } else if thread.status.running() {
                super::tab_stop(window, cx, "stop-focus")
            } else {
                super::tab_stop(window, cx, "thread-actions-focus")
            };
            self.header_first = Some(first);
        }
        let controls = thread
            .as_ref()
            .map(|thread| self.thread_controls(thread, window, cx));
        Some(
            h_flex()
                .id("page-header")
                .track_focus(&self.header_group)
                .group("page-header")
                .ui_container()
                .flex_none()
                .w_full()
                .items_center()
                .gap_sm(cx)
                .px(px(space(SpaceStep::Md, cx)))
                .h(px(crate::design::fixed::HEADER_HEIGHT))
                .when(!self.panes.left, |row| row.child(Self::show_list(cx)))
                .child(heading)
                .child(self.drawer_doors(changed, revealed, cx))
                .child(
                    div()
                        .id("header-actions")
                        .flex()
                        .items_center()
                        .gap(px(space(SpaceStep::Sm, cx)))
                        .when(!revealed, |row| row.opacity(0.))
                        .group_hover("page-header", |row| row.opacity(1.))
                        .children(controls)
                        .ui_observe_as(Facts {
                            role: Role::Group,
                            value: Some(if revealed { "shown" } else { "hidden" }.into()),
                            ..Facts::button("Header actions")
                        }),
                )
                .into_any_element(),
        )
    }

    // The header's controls wait for the pointer or the keyboard: nothing at rest but the title,
    // its project and the change count.
    fn header_revealed(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let held = [
            super::tab_stop(window, cx, "stop-focus"),
            super::tab_stop(window, cx, "thread-actions-focus"),
            super::tab_stop(window, cx, "restore-focus"),
            self.right.toggle_focus.clone(),
        ];
        held.iter().any(|focus| focus.is_focused(window))
            || super::header::focuses(window, cx)
                .iter()
                .any(|focus| focus.is_focused(window))
    }

    // The door back to the list while it is hidden, so the key is not the only way.
    fn show_list(cx: &mut Context<Self>) -> AnyElement {
        let focus = cx.focus_handle().tab_stop(true);
        div()
            .id("left-sidebar-toggle")
            .track_focus(&focus)
            .key_context("SidebarRow")
            .ui_observe_as(Facts {
                value: Some("hidden".into()),
                focus: Some(focus.clone()),
                ..Facts::button("Show list")
            })
            .on_action(
                cx.listener(|_, _: &crate::kagan::sidebar::ActivateRow, window, cx| {
                    window.dispatch_action(Box::new(crate::kagan::ToggleSidebar), cx);
                }),
            )
            .on_click(cx.listener(|_, _, window, cx| {
                window.dispatch_action(Box::new(crate::kagan::ToggleSidebar), cx);
            }))
            .child(
                design::IconButton::new(
                    "left-sidebar-toggle-button",
                    IconName::PanelLeftOpen,
                    "Show list",
                )
                .tooltip("Show list  ⌘B")
                .focus(&focus)
                .tab_stop(false),
            )
            .into_any_element()
    }

    fn changed_files(&self, cx: &App) -> usize {
        if !self.thread_visible(cx) || self.changes.thread != self.shown_thread(cx) {
            return 0;
        }
        self.changes.files.len()
    }

    // The one action has two looks: its count while the thread has changes, the mark when it has none.
    fn drawer_doors(&self, changed: usize, revealed: bool, cx: &mut Context<Self>) -> AnyElement {
        let open = self.right_drawn();
        let nothing = !open && !self.has_right_content(cx);
        let name: SharedString = if open {
            "Hide panels".into()
        } else {
            "Show panels".into()
        };
        let value: SharedString = if open {
            "shown".into()
        } else if changed > 0 {
            format!("hidden, {changed} changed").into()
        } else {
            "hidden".into()
        };
        let tip = if nothing {
            "Open a thread to see its changes, or wait for a question."
        } else if changed > 0 && !open {
            "This thread has changed files. Show panels  ⌘⌥B."
        } else {
            "Panels  ⌘⌥B"
        };
        let facts = Facts {
            role: Role::Button,
            name,
            value: Some(value),
            disabled: self.in_settings() || nothing,
            selected: Some(open),
            focus: Some(self.right.toggle_focus.clone()),
            hint: Some(tip.into()),
        };
        let dispatch = cx.listener(|_, _: &gpui_kit::ClickEvent, window, cx| {
            window.dispatch_action(Box::new(ToggleRightSidebar), cx);
        });
        if changed > 0 && !open {
            // The count is the door: one look for the one action, and the icon stays for a
            // thread with nothing to show.
            return div()
                .id("right-sidebar-toggle")
                .ui_observe_as(facts)
                .flex_shrink_0()
                .child(
                    gpui_kit::component::button::Button::new("right-sidebar-toggle-button")
                        .ghost()
                        .h(px(crate::design::fixed::CHIP_HEIGHT))
                        .px(px(space(SpaceStep::Sm, cx)))
                        .rounded_full()
                        .border_1()
                        .border_color(cx.theme().border)
                        .track_focus(&self.right.toggle_focus)
                        .tooltip(tip)
                        .child(
                            div()
                                .id("right-sidebar-changes")
                                .ui_observe_as(Facts::label(
                                    "Changed files",
                                    format!("{changed} changed"),
                                ))
                                .type_caption(cx)
                                .text_color(cx.theme().muted_foreground)
                                .child(format!("{changed} changed")),
                        )
                        .on_click(dispatch),
                )
                .into_any_element();
        }
        div()
            .id("right-sidebar-toggle")
            .ui_observe_as(facts)
            .when(!revealed, |door| door.opacity(0.))
            .group_hover("page-header", |door| door.opacity(1.))
            .child(
                design::IconButton::new(
                    "right-sidebar-toggle-button",
                    IconName::PanelRight,
                    "Panels",
                )
                .tooltip(tip)
                .selected(open)
                .focus(&self.right.toggle_focus)
                .on_click(dispatch),
            )
            .into_any_element()
    }

    /// Keeps the native window title on the shown thread, project and all.
    pub(super) fn sync_window_title(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let thread = self
            .thread_visible(cx)
            .then(|| self.shown_thread(cx))
            .flatten()
            .and_then(|id| self.record(&id, cx).cloned());
        let project = thread
            .as_ref()
            .and_then(|thread| self.sidebar.read(cx).project(&thread.project_id))
            .map(|project| project.name.clone());
        let title = thread.as_ref().map_or_else(
            || super::TITLE.to_owned(),
            |thread| {
                project.as_ref().map_or_else(
                    || thread.title.clone(),
                    |project| format!("{} — {project}", thread.title),
                )
            },
        );
        if self.window_title != title {
            window.set_window_title(&title);
            self.window_title = title;
        }
    }

    /// The one calm banner at the top of the list while a thread needs the person.
    pub(super) fn needs_banner(&self, cx: &App) -> Option<AnyElement> {
        let shown = self.shown_thread(cx);
        let questions = self.questions.read(cx);
        let mut threads: Vec<_> = self
            .listed(cx)
            .filter(|thread| Some(&thread.id) != shown.as_ref())
            .filter(|thread| questions.needs_you(thread))
            .collect();
        threads.sort_by(|left, right| {
            (left.latest_attention_at, &left.id).cmp(&(right.latest_attention_at, &right.id))
        });
        let count = threads.len();
        let next = threads.first()?.title.clone();
        // One waiting thread that is already in view is its own banner; only a row scrolled out
        // of sight, or two or more waiting, needs the line.
        if count == 1 {
            let row = format!("{}{}", super::sidebar::THREAD_ROW, threads[0].id);
            if self.sidebar.read(cx).row_in_view(&row, cx) == Some(true) {
                return None;
            }
        }
        let line = if count == 1 {
            next
        } else {
            format!("{count} need you")
        };
        let keys = super::controls::bound_keys(&super::navigation::NextThreadNeedingYou, cx);
        let hint = (!keys.is_empty())
            .then(|| format!("Go to the next thread that needs you ({keys})").into());
        let amber = crate::theme::Tone::Needs.color(cx);
        Some(
            v_flex()
                .id("activity-needs")
                .group("needs-banner")
                .w_full()
                .flex_none()
                .mb(px(space(SpaceStep::Sm, cx)))
                .px(px(space(SpaceStep::Sm, cx)))
                .py(px(space(SpaceStep::Xs, cx)))
                .gap(px(crate::design::fixed::GAP_TIGHT))
                .rounded(px(radius(cx)))
                .bg(amber.opacity(0.11))
                .text_color(cx.theme().foreground)
                .on_click(|_, window, cx| {
                    window.dispatch_action(Box::new(super::navigation::NextThreadNeedingYou), cx);
                })
                .ui_observe_as(Facts {
                    role: Role::Button,
                    name: "Needs you".into(),
                    value: Some(count.to_string().into()),
                    disabled: false,
                    selected: None,
                    focus: None,
                    hint,
                })
                .child(
                    div()
                        .id("needs-banner-line")
                        .ui_observe_as(Facts::label(line.clone(), line.clone()))
                        .min_w_0()
                        .text_ellipsis()
                        .type_body(cx)
                        .child(line),
                )
                .child(
                    h_flex()
                        .items_center()
                        .gap(px(space(SpaceStep::Sm, cx)))
                        .when(count == 1, |row| {
                            row.child(
                                div()
                                    .id("rail-waiting")
                                    .ui_container()
                                    .aria_label("needs you")
                                    .type_caption(cx)
                                    .text_color(amber)
                                    .child("needs you"),
                            )
                        })
                        .child(div().flex_1())
                        .when(!keys.is_empty(), |row| {
                            row.child(
                                div()
                                    .id("needs-key")
                                    .ui_container()
                                    .flex_none()
                                    .type_caption(cx)
                                    .text_color(cx.theme().muted_foreground)
                                    .invisible()
                                    .group_hover("needs-banner", gpui_kit::Styled::visible)
                                    .child(keys),
                            )
                        }),
                )
                .into_any_element(),
        )
    }

    /// The drawer's home on the sky beside the page: 8 points clear of both, no fill or edge.
    pub(super) fn drawer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let inset = crate::design::fixed::PAGE_INSET;
        div()
            .id("page-drawer")
            .ui_container()
            .key_context("RightDrawer")
            .flex_none()
            .w(px(super::right::WIDTH + inset))
            .h_full()
            .min_h_0()
            .pt(px(inset))
            .pb(px(inset))
            .child(
                div()
                    .id("page-drawer-column")
                    .ui_container()
                    .w(px(super::right::WIDTH))
                    .h_full()
                    .min_h_0()
                    .child(super::right::render(self, window, cx)),
            )
            .into_any_element()
    }

    /// The 8 point band of sky above the page and the list. It moves the window.
    pub(super) fn drag_strip(cx: &mut Context<Self>) -> impl IntoElement {
        let top = space(SpaceStep::Sm, cx);
        div()
            .id("window-drag")
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(px(top))
            .window_control_area(gpui_kit::WindowControlArea::Drag)
            .ui_container()
    }
}

// A worktree's folder is named after its branch, so the branch is said once.
fn place_words(thread: &Thread, cx: &App) -> Option<String> {
    let workspace = Workspace::global(cx);
    let workspace = workspace.read(cx);
    let environment = workspace.environment(thread.environment_id.as_ref()?)?;
    let environment = environment.read(cx).record();
    Some(match environment.provider {
        EnvironmentProvider::Worktree => {
            let branch = environment.branch.clone().or_else(|| {
                environment
                    .path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
            })?;
            format!("worktree {branch}")
        }
        EnvironmentProvider::Project => "project folder".to_owned(),
        EnvironmentProvider::Personal => "personal folder".to_owned(),
    })
}

/// The lifted page: `bg` over the sky, the one radius, a hairline edge, and the work alone.
pub(super) fn page_frame(header: Option<AnyElement>, work: AnyElement, cx: &App) -> AnyElement {
    div()
        .id("page")
        .ui_container()
        .flex_1()
        .min_w_0()
        .h_full()
        .min_h_0()
        .pt(px(space(SpaceStep::Sm, cx)))
        .pr(px(space(SpaceStep::Sm, cx)))
        .pb(px(space(SpaceStep::Sm, cx)))
        .pl(px(space(SpaceStep::Sm, cx)))
        .child(
            div()
                .id("page-surface")
                .ui_container()
                .size_full()
                .min_h_0()
                .bg(page_ground(cx))
                .rounded(px(radius(cx)))
                .border_1()
                .border_color(cx.theme().border)
                .child(
                    v_flex()
                        .size_full()
                        .min_h_0()
                        .children(header)
                        .child(div().flex_1().min_h_0().min_w_0().child(work)),
                )
                // A rounded clip hides the scene's quads from a screenshot; four masks carve
                // the corners instead, so the work never paints past the page's radius.
                .child(corner_masks(cx)),
        )
        .into_any_element()
}

fn corner_masks(cx: &App) -> AnyElement {
    let r = radius(cx);
    let step = crate::design::fixed::CORNER_STEP;
    let mut masks = Vec::new();
    for (top, left) in [(true, true), (true, false), (false, true), (false, false)] {
        let mut row = 0u16;
        while f32::from(row) * step < r {
            let y = f32::from(row) * step;
            let width = r - (r * r - (r - y - step / 2.).powi(2)).max(0.).sqrt();
            row += 1;
            if width < 0.2 {
                continue;
            }
            let strip = div()
                .absolute()
                .h(px(step))
                .w(px(width + 0.7))
                .bg(crate::theme::sky(cx));
            let strip = match (top, left) {
                (true, true) => strip.top(px(y)).left_0(),
                (true, false) => strip.top(px(y)).right_0(),
                (false, true) => strip.bottom(px(y)).left_0(),
                (false, false) => strip.bottom(px(y)).right_0(),
            };
            masks.push(strip);
        }
    }
    div()
        .id("page-corners")
        .ui_container()
        .absolute()
        .inset_0()
        .children(masks)
        .into_any_element()
}

/// The page's own background: `bg`, the one step above the sky.
pub(super) fn page_ground(cx: &App) -> Hsla {
    cx.theme().background
}
