use crate::design::{Empty, PageClose, PageHeader, scroll_port};
use crate::theme::{SpaceScale as _, SpaceStep, TypeScale as _, fixed, row_height, space};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Escape, Input, InputEvent, InputState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    Disableable as _, IconName, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, Entity, FocusHandle, Focusable as _,
    InteractiveElement as _, IntoElement, KeyBinding, ParentElement as _, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, actions, div, px,
};
use kg_core::Workspace;
use kg_domain::{
    EnvironmentId, EnvironmentOp, EnvironmentProvider, Op, OpResult, Thread, ThreadId, ThreadOp,
    Visibility, newest_first,
};

use super::Kagan;
use super::controls::control;
use super::sidebar::{parent_suffixes, project_name};
use super::toast::Toast;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

actions!(
    archived,
    [
        OpenArchivedRow,
        CloseArchived,
        EscapeArchived,
        NextField,
        PreviousField
    ]
);

pub(in crate::kagan) fn in_archived_list(thread: &Thread) -> bool {
    thread.visibility == Visibility::Visible && thread.archived_at.is_some()
}

pub(super) enum List {
    Loading,
    Listed(Vec<Thread>),
}

pub(crate) fn bindings() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new("enter", OpenArchivedRow, Some("ArchivedRow")),
        KeyBinding::new("space", OpenArchivedRow, Some("ArchivedRow")),
        // The empty page draws no search, so its Escape cannot be the input's.
        KeyBinding::new("escape", EscapeArchived, Some("ArchivedClose")),
        // A row or the note's Delete holds the keyboard on a listed page: Escape closes the page,
        // and the search's own Escape stays the kit input's, which is the deeper context.
        KeyBinding::new("escape", EscapeArchived, Some("ArchivedPage")),
        KeyBinding::new("tab", NextField, Some("ArchivedPage")),
        KeyBinding::new("shift-tab", PreviousField, Some("ArchivedPage")),
    ]
}

pub(super) fn watch(query: &Entity<InputState>, cx: &mut Context<Kagan>) -> Subscription {
    cx.subscribe(query, |_, _, event, cx| {
        if matches!(event, InputEvent::Change) {
            cx.notify();
        }
    })
}

impl Kagan {
    pub(super) fn show_archived(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.screen.remember_center(window, cx);
        self.cancel_build_start();
        self.dismiss_thread_menus(cx);
        self.close_rename();
        self.open_center(super::screen::Center::Archived(List::Loading), window, cx);
        self.load_retired(cx);
        // Once the rows arrive, an empty list keeps the keyboard on Close; a filled one moves it
        // into the search, which only exists while there is something to search.
        self.archive_focus = true;
        cx.notify();
    }

    pub(super) fn load_retired(&mut self, cx: &mut Context<Self>) {
        let listed = Workspace::dispatch(
            Op::Thread(ThreadOp::List {
                project_id: None,
                archived: Some(true),
                limit: None,
                before: None,
            }),
            cx,
        );
        self.retired_load = cx.spawn(async move |this, cx| {
            let Ok(OpResult::Threads(mut threads)) = listed.await else {
                return;
            };
            threads.retain(in_archived_list);
            threads.sort_by(newest_first);
            _ = this.update(cx, |this, cx| {
                if !this.shows_archived() {
                    return;
                }
                let was_empty = matches!(
                    this.screen.current(),
                    super::screen::Center::Archived(List::Listed(listed)) if listed.is_empty()
                );
                let now_empty = threads.is_empty();
                this.screen.list_archived(threads);
                // The row that had the keyboard is gone; Close is the page's only control left.
                if now_empty && !was_empty {
                    this.archive_focus = true;
                }
                cx.notify();
            });
        });
    }

    pub(super) fn shows_archived(&self) -> bool {
        matches!(self.screen.current(), super::screen::Center::Archived(_))
    }

    // The archived set the page lists, borrowed: a frame draws it without a copy.
    fn archived_listed(&self) -> Option<&[Thread]> {
        match self.screen.current() {
            super::screen::Center::Archived(List::Listed(threads)) => Some(threads),
            _ => None,
        }
    }

    fn delete_archived(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.archive_deleting = true;
        self.screen.expect_page_question();
        self.run_then(
            Op::Thread(ThreadOp::DeleteArchived),
            cx,
            |this, result, window, cx| {
                this.archive_deleting = false;
                this.screen.take_page_question();
                if let Ok(OpResult::Text(ref said)) = result {
                    this.show_toast(Toast::said(said.clone()), cx);
                }
                this.finish(result, "delete the archived threads", window, cx);
                this.load_retired(cx);
            },
        );
    }

    // One thread's delete asks its own question, which the page raised, so it opens on Cancel.
    fn delete_thread(&mut self, id: ThreadId, cx: &mut Context<Self>) {
        self.screen.expect_page_question();
        self.run_then(
            Op::Thread(ThreadOp::Delete {
                id,
                approval_thread_id: None,
            }),
            cx,
            |this, result, window, cx| {
                this.screen.take_page_question();
                this.finish(result, "delete the thread", window, cx);
                this.load_retired(cx);
            },
        );
    }

    // The page's ring in the order the keyboard walks it: Close, the search, Delete all, then each
    // row's stops (the row, Restore, Delete). A control the frame does not draw or cannot take is
    // not a step: while a delete runs the search and Delete all go, and an empty list draws neither.
    fn ring(&self, cx: &App) -> Vec<FocusHandle> {
        let mut ring = vec![self.archive_close_focus.clone()];
        let listed = self.archived_listed();
        let empty = listed.is_some_and(<[Thread]>::is_empty);
        let freeing = Workspace::global(cx).read(cx).freeing_space();
        if !freeing && !empty {
            ring.push(self.archive_query.focus_handle(cx));
        }
        if !freeing && !self.archive_deleting && listed.is_some_and(|threads| !threads.is_empty()) {
            ring.push(self.archive_delete_focus.clone());
        }
        ring.extend(self.archive_rows.iter().cloned());
        ring
    }

    fn step_field(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let ring = self.ring(cx);
        if ring.len() > 1
            && let Some(current) = window.focused(cx)
            && let Some(at) = ring
                .iter()
                .position(|handle| *handle == current)
                .or_else(|| {
                    ring.iter()
                        .position(|handle| handle.contains(&current, window))
                })
        {
            let next = if forward {
                (at + 1) % ring.len()
            } else {
                (at + ring.len() - 1) % ring.len()
            };
            window.focus(&ring[next], cx);
            if self.archive_rows.contains(&ring[next]) {
                self.reveal_archived_row(window, cx);
            }
            cx.notify();
            return;
        }
        // A control outside the ring still steps; a step that leaves the page comes back to Close.
        if forward {
            window.focus_next(cx);
        } else {
            window.focus_prev(cx);
        }
        let held = window
            .focused(cx)
            .is_some_and(|current| ring.iter().any(|handle| handle.contains(&current, window)));
        if !held {
            let close = self.archive_close_focus.clone();
            window.focus(&close, cx);
        }
        cx.notify();
    }

    // A row the keyboard reaches can sit below the fold, where the person sees no ring; the list
    // scrolls it whole into view with the 8-point room Settings gives a stop.
    fn reveal_archived_row(&self, window: &Window, cx: &App) {
        let Some(row) = crate::ui_registry::focused_bounds(window, cx) else {
            return;
        };
        let view = self.archive_scroll.bounds();
        if view.size.height <= px(0.) {
            return;
        }
        let room = px(space(SpaceStep::Sm, cx));
        let current = self.archive_scroll.offset();
        let y = if row.bottom() + room > view.bottom() {
            current.y - (row.bottom() + room - view.bottom())
        } else if row.top() - room < view.top() {
            current.y + (view.top() - (row.top() - room))
        } else {
            return;
        };
        self.archive_scroll
            .set_offset(gpui_kit::point(current.x, y));
    }

    // Escape unwinds one layer: a question drawn for this page closes first, and the page stays.
    fn escape_archived(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.close_question_drawer(window, cx) {
            self.close_archived(window, cx);
        }
    }

    fn close_archived(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.shows_archived() {
            self.screen.close();
            self.return_focus(super::screen::FocusReturn::Center, window, cx);
            cx.notify();
        }
    }
}

pub(super) fn list(
    kagan: &mut Kagan,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> impl IntoElement {
    let query = kagan.archive_query.read(cx).value().trim().to_lowercase();
    let (listed_now, empty) = match kagan.archived_listed() {
        Some(threads) => (true, threads.is_empty()),
        None => (false, false),
    };
    let freeing = Workspace::global(cx).read(cx).freeing_space();
    let close = kagan.archive_close_focus.clone();
    let opened = listed_now && std::mem::take(&mut kagan.archive_focus);
    if opened {
        let target = if empty {
            close.clone()
        } else {
            kagan.archive_query.focus_handle(cx)
        };
        window.focus(&target, cx);
    }
    if listed_now {
        // A search or a row that held the keyboard was just removed; the page's one control left
        // is Close. `window.focused` can still name the removed handle, so the count decides.
        if empty && !kagan.archive_was_empty && !opened {
            window.focus(&close, cx);
        }
        kagan.archive_was_empty = empty;
    }
    let listed = kagan.archived_listed();
    let count = listed.map_or(0, <[Thread]>::len);
    let (body, rows) = archived_body(kagan, &query, listed, window, cx);
    kagan.archive_rows = rows;
    let header = PageHeader::new("archived-title", "Archived")
        .subtitle(archived_count(count))
        .close(PageClose::action("archived-close", close, CloseArchived).context("ArchivedClose"));
    v_flex()
        .size_full()
        .min_h_0()
        .p_xl(cx)
        .gap(px(space(SpaceStep::Sm, cx)))
        .key_context("ArchivedPage")
        .on_action(cx.listener(|this, _: &NextField, window, cx| {
            this.step_field(true, window, cx);
        }))
        .on_action(cx.listener(|this, _: &PreviousField, window, cx| {
            this.step_field(false, window, cx);
        }))
        .on_action(cx.listener(|this, _: &Escape, window, cx| {
            this.escape_archived(window, cx);
        }))
        .on_action(cx.listener(|this, _: &EscapeArchived, window, cx| {
            this.escape_archived(window, cx);
        }))
        .on_action(cx.listener(|this, _: &CloseArchived, window, cx| {
            this.close_archived(window, cx);
        }))
        .child(header)
        .when(freeing && count == 0, |page| {
            page.child(note(cx, "archived-cleaning", "Freeing space…"))
        })
        .when(!freeing && !empty, |page| {
            page.child(
                div()
                    .id("archived-search")
                    .ui_observe_as(Facts::input(
                        "Search archived threads",
                        &kagan.archive_query,
                        cx,
                    ))
                    .child(
                        Input::new(&kagan.archive_query)
                            .text_size(gpui_kit::px(crate::theme::type_body(cx)))
                            .prefix(IconName::Search),
                    ),
            )
        })
        .when(count > 0, |page| page.child(action_row(kagan, cx)))
        .child(retired_list(kagan, body, cx))
}

// The list's one scroll line: the rows end before the six-point gutter the thumb sits in, and a
// fade softens the row the viewport cuts under the note while the list is scrolled.
fn retired_list(kagan: &Kagan, body: AnyElement, cx: &mut Context<Kagan>) -> AnyElement {
    let scroll = &kagan.archive_scroll;
    let scrolled = scroll.offset().y < px(0.);
    div()
        .id("archived-list")
        .ui_container()
        .flex_1()
        .min_h_0()
        .relative()
        .child(scroll_port(
            "archived-scroll",
            "archived-rows",
            "archived-scrollbar",
            vec![body],
            scroll,
            cx,
        ))
        .when(scrolled, |list| list.child(top_fade(cx)))
        .into_any_element()
}

fn top_fade(cx: &App) -> AnyElement {
    div()
        .id("archived-top-fade")
        .ui_container()
        .absolute()
        .top_0()
        .left_0()
        .right(px(fixed::SCROLL_GUTTER))
        .child(crate::design::popover::fade_on(
            crate::design::popover::Edge::Top,
            cx.theme().background,
            cx,
        ))
        .into_any_element()
}

// What the list column shows: nothing while loading, the two empty states, or the rows. The row
// handles come back with the body, so the caller stores them after its borrow of the set ends.
fn archived_body(
    kagan: &Kagan,
    query: &str,
    listed: Option<&[Thread]>,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> (AnyElement, Vec<FocusHandle>) {
    let Some(threads) = listed else {
        return (div().into_any_element(), Vec::new());
    };
    let matched: Vec<&Thread> = threads
        .iter()
        .filter(|thread| query.is_empty() || thread.title.to_lowercase().contains(query))
        .collect();
    if threads.is_empty() {
        return (
            Empty::new(
                "archived-empty",
                "No archived threads.",
                "Archive a thread from its menu; Restore brings it back.",
                gpui_kit::assets::IconName::Archive,
            )
            .page()
            .into_any_element(),
            Vec::new(),
        );
    }
    if matched.is_empty() {
        return (
            Empty::new(
                "archived-empty",
                "No archived threads match.",
                "Clear the search to see them all.",
                gpui_kit::assets::IconName::Search,
            )
            .page()
            .into_any_element(),
            Vec::new(),
        );
    }
    let shown = kagan.shown_thread(cx);
    // The words the sidebar and the header already use for a project, so two projects with one
    // name read the same on every surface.
    let (projects, suffixes) = {
        let sidebar = kagan.sidebar.read(cx);
        let projects = sidebar.listing.projects.clone();
        let suffixes = parent_suffixes(&projects);
        (projects, suffixes)
    };
    let mut focuses = Vec::with_capacity(matched.len() * 3);
    let mut shown_removal: Vec<EnvironmentId> = Vec::new();
    let rows: Vec<AnyElement> = matched
        .iter()
        .map(|thread| {
            let project = project_name(&projects, &suffixes, &thread.project_id);
            // Rows that share one failed environment show its line once, on the first of them.
            let removal = match removal_of(thread, cx) {
                Some((environment, message)) if !shown_removal.contains(&environment) => {
                    shown_removal.push(environment.clone());
                    Some((environment, message))
                }
                _ => None,
            };
            let retry = removal.as_ref().map(|(environment, _)| {
                super::tab_stop(
                    window,
                    cx,
                    SharedString::from(format!("retry-removal-{environment}")),
                )
            });
            let controls = RowControls {
                row: super::tab_stop(
                    window,
                    cx,
                    SharedString::from(format!("archived-row-{}", thread.id)),
                ),
                restore: super::tab_stop(
                    window,
                    cx,
                    SharedString::from(format!("archived-restore-{}", thread.id)),
                ),
                delete: super::tab_stop(
                    window,
                    cx,
                    SharedString::from(format!("archived-thread-delete-{}", thread.id)),
                ),
                retry,
            };
            focuses.extend([
                controls.row.clone(),
                controls.restore.clone(),
                controls.delete.clone(),
            ]);
            focuses.extend(controls.retry.clone());
            retired_row(
                thread,
                project,
                shown.as_ref() == Some(&thread.id),
                controls,
                removal,
                cx,
            )
            .into_any_element()
        })
        .collect();
    (
        v_flex().gap_0p5().children(rows).into_any_element(),
        focuses,
    )
}

fn archived_count(count: usize) -> String {
    if count == 1 {
        "1 thread".to_owned()
    } else {
        format!("{count} threads")
    }
}

// The page's one delete. It names every archived thread, so the person reads the count before the
// question asks. It reads Deleting… only once the delete runs, and takes no input while it waits or runs.
fn delete_control(kagan: &Kagan, cx: &mut Context<Kagan>) -> AnyElement {
    let freeing = Workspace::global(cx).read(cx).freeing_space();
    let busy = kagan.archive_deleting || freeing;
    let label: SharedString = if freeing {
        "Deleting…".into()
    } else {
        let count = kagan.archived_listed().map_or(0, <[Thread]>::len);
        format!("Delete all {count}…").into()
    };
    let focus = kagan.archive_delete_focus.clone();
    control(
        "archived-delete",
        Facts {
            focus: Some(focus.clone()),
            ..Facts::button(label.clone())
        },
        Button::new("archived-delete-button")
            .small()
            .outline()
            .label(label)
            .track_focus(&focus)
            .tab_stop(!busy)
            .disabled(busy)
            .on_click(cx.listener(|this, _, window, cx| this.delete_archived(window, cx))),
    )
    .into_any_element()
}

fn action_row(kagan: &Kagan, cx: &mut Context<Kagan>) -> AnyElement {
    let freeing = Workspace::global(cx).read(cx).freeing_space();
    let text = if freeing {
        note(cx, "archived-cleaning", "Freeing space…")
    } else {
        note(
            cx,
            "archived-note",
            "Restoring brings the thread back. The program stays stopped.",
        )
    };
    h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .gap(px(space(SpaceStep::Sm, cx)))
        .child(text)
        .child(delete_control(kagan, cx))
        .into_any_element()
}

fn note(cx: &App, id: &'static str, text: &'static str) -> AnyElement {
    div()
        .id(id)
        .ui_container()
        .aria_label(text)
        .py_2()
        .type_caption(cx)
        .text_color(cx.theme().muted_foreground)
        .child(text)
        .into_any_element()
}

// The stops one archived row draws, in the order Tab walks them: the row, Restore, then Delete,
// then the Retry of a failed removal the row shows.
struct RowControls {
    row: FocusHandle,
    restore: FocusHandle,
    delete: FocusHandle,
    retry: Option<FocusHandle>,
}

#[expect(
    clippy::too_many_lines,
    reason = "one archived row is its line and its two actions, one unit a reader follows top to bottom"
)]
fn retired_row(
    thread: &Thread,
    project: String,
    selected: bool,
    controls: RowControls,
    removal: Option<(EnvironmentId, String)>,
    cx: &mut Context<Kagan>,
) -> impl IntoElement {
    let RowControls {
        row: focus,
        restore: restore_focus,
        delete: delete_focus,
        retry,
    } = controls;
    let id = thread.id.clone();
    let open = id.clone();
    let restore = id.clone();
    let remove = id.clone();
    let chosen = id.clone();
    let title: SharedString = thread.title.clone().into();
    let said: SharedString = format!("Restored “{}”", thread.title).into();
    let project: SharedString = project.into();
    let child = thread.parent_thread_id.is_some();
    let caption = project.clone();
    v_flex()
        .w_full()
        .gap(px(space(SpaceStep::Xs, cx)))
        .child(
            h_flex()
                .w_full()
                .items_center()
                .gap(px(space(SpaceStep::Sm, cx)))
                .when(child, |line| line.pl(px(fixed::CHILD_INDENT)))
                .child(
                    h_flex()
                        .id(ElementId::Name(format!("thread-{id}").into()))
                        .key_context("ArchivedRow")
                        .role(Role::TreeItem)
                        .aria_label(title.clone())
                        .aria_selected(selected)
                        .flex_1()
                        .min_w_0()
                        .h(px(row_height(cx)))
                        .px(px(space(SpaceStep::Sm, cx)))
                        .gap(px(space(SpaceStep::Sm, cx)))
                        .items_center()
                        .rounded(cx.theme().radius)
                        .type_body(cx)
                        .when(selected, |row| {
                            row.font_medium().bg(cx.theme().sidebar_accent)
                        })
                        .when(!selected, |row| {
                            row.hover(|row| row.bg(cx.theme().list_hover))
                        })
                        .focus(|row| row.border_1().border_color(cx.theme().ring))
                        .ui_observe_as(Facts {
                            role: Role::TreeItem,
                            selected: Some(selected),
                            focus: Some(focus),
                            ..Facts::button(title.clone())
                        })
                        .on_action(cx.listener(move |this, _: &OpenArchivedRow, window, cx| {
                            this.select(open.clone(), window, cx);
                        }))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.select(chosen.clone(), window, cx);
                        }))
                        .child(
                            div()
                                .id(ElementId::Name(format!("thread-{id}-title").into()))
                                .ui_container()
                                .flex_1()
                                .min_w_0()
                                .min_w(px(fixed::ROW_TITLE_FLOOR))
                                .text_ellipsis()
                                .child(title),
                        )
                        .child(
                            div()
                                .id(ElementId::Name(format!("thread-project-{id}").into()))
                                .ui_container()
                                .aria_label(caption.clone())
                                .min_w_0()
                                .type_caption(cx)
                                .text_color(cx.theme().muted_foreground)
                                .text_ellipsis()
                                .tooltip(move |window, cx| {
                                    Tooltip::new(caption.clone()).build(window, cx)
                                })
                                .child(project),
                        ),
                )
                .child(control(
                    ElementId::Name(format!("restore-{restore}").into()),
                    Facts {
                        focus: Some(restore_focus.clone()),
                        ..Facts::button("Restore")
                    },
                    Button::new(SharedString::from(format!("restore-control-{restore}")))
                        .small()
                        .ghost()
                        .label("Restore")
                        .track_focus(&restore_focus)
                        .tab_stop(true)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let said = said.clone();
                            this.run_then(
                                Op::Thread(ThreadOp::Unarchive {
                                    id: restore.clone(),
                                }),
                                cx,
                                move |this, result, window, cx| {
                                    if result.is_ok() {
                                        this.show_toast(Toast::said(said.to_string()), cx);
                                    }
                                    this.finish(result, "restore the thread", window, cx);
                                },
                            );
                        })),
                ))
                .child(control(
                    ElementId::Name(format!("delete-{id}").into()),
                    Facts {
                        focus: Some(delete_focus.clone()),
                        ..Facts::button("Delete")
                    },
                    Button::new(SharedString::from(format!("delete-control-{id}")))
                        .small()
                        .ghost()
                        .label("Delete")
                        .text_color(cx.theme().muted_foreground)
                        .track_focus(&delete_focus)
                        .tab_stop(true)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.delete_thread(remove.clone(), cx);
                        })),
                )),
        )
        .when_some(
            removal.zip(retry),
            |row, ((environment, message), retry)| {
                row.child(removal_line(&environment, &id, message, retry, cx))
            },
        )
}

fn removal_of(thread: &Thread, cx: &App) -> Option<(EnvironmentId, String)> {
    let id = thread.environment_id.as_ref()?;
    let environment = Workspace::global(cx).read(cx).environment(id)?.clone();
    let record = environment.read(cx).record();
    if record.provider != EnvironmentProvider::Worktree {
        return None;
    }
    record.error.clone().map(|error| (record.id.clone(), error))
}

// A failed folder removal: one muted line in the thread's row. The git text goes to its tooltip.
fn removal_line(
    environment: &EnvironmentId,
    thread: &ThreadId,
    message: String,
    retry_focus: FocusHandle,
    cx: &mut Context<Kagan>,
) -> AnyElement {
    let retry = environment.clone();
    let details = message;
    v_flex()
        .w_full()
        .gap_1()
        .px_2()
        .items_start()
        .child(
            div()
                .id(ElementId::Name(format!("removal-{thread}").into()))
                .ui_container()
                .aria_label("Its folder could not be removed.")
                .w_full()
                .type_body(cx)
                .text_color(cx.theme().muted_foreground)
                .tooltip(move |window, cx| Tooltip::new(details.clone()).build(window, cx))
                .child("Its folder could not be removed."),
        )
        .child(control(
            ElementId::Name(format!("retry-removal-{environment}").into()),
            Facts {
                focus: Some(retry_focus.clone()),
                ..Facts::button("Retry")
            },
            Button::new(SharedString::from(format!(
                "retry-removal-control-{environment}"
            )))
            .small()
            .outline()
            .label("Retry")
            .track_focus(&retry_focus)
            .tab_stop(true)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.run(
                    Op::Environment(EnvironmentOp::Remove { id: retry.clone() }),
                    "remove the worktree",
                    cx,
                );
            })),
        ))
        .into_any_element()
}

#[cfg(test)]
#[path = "archived_test.rs"]
mod tests;
