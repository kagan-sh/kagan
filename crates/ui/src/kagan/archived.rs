use crate::design::{PageClose, PageHeader, scroll_port};
use crate::kagan::archived::state::{List, OpenArchivedRow, Page, in_archived_list};
use crate::theme::{SpaceScale as _, SpaceStep, TypeScale as _, fixed, space};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AppContext as _, Context, FocusHandle, Focusable as _,
    InteractiveElement as _, IntoElement, KeyBinding, ParentElement as _, ScrollHandle,
    SharedString, StatefulInteractiveElement as _, Styled as _, Task, Window, actions, div, px,
};
use kg_domain::{Op, OpResult, Thread, ThreadId, ThreadOp, newest_first};
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::input::{Escape, Input, InputEvent, InputState};
use kg_kit::component::{IconName, h_flex, v_flex};

use super::Kagan;
use crate::HostClient;
use crate::kagan::toast::state::Toast;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

actions!(
    archived,
    [CloseArchived, EscapeArchived, NextField, PreviousField]
);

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

impl Page {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("Search archived threads"));
        let watch = cx.subscribe(&query, |_, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        Self {
            close_focus: cx.focus_handle().tab_stop(true),
            delete_focus: cx.focus_handle().tab_stop(true),
            load: Task::ready(()),
            query,
            rows: Vec::new(),
            scroll: ScrollHandle::default(),
            focus_on_load: false,
            was_empty: false,
            deleting: false,
            _watch: watch,
        }
    }

    pub(in crate::kagan) fn close_focus(&self) -> FocusHandle {
        self.close_focus.clone()
    }

    pub(in crate::kagan) fn query_focus(&self, cx: &App) -> FocusHandle {
        self.query.focus_handle(cx)
    }
}

impl Kagan {
    pub(super) fn show_archived(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.screen.remember_center(window, cx);
        self.cancel_build_start();
        self.dismiss_thread_menus(cx);
        self.close_rename();
        self.open_center(
            crate::kagan::screen::state::Center::Archived(List::Loading),
            window,
            cx,
        );
        self.load_retired(cx);
        // Once the rows arrive, an empty list keeps the keyboard on Close; a filled one moves it
        // into the search, which only exists while there is something to search.
        self.archived
            .update(cx, |page, _| page.focus_on_load = true);
        cx.notify();
    }

    pub(super) fn load_retired(&mut self, cx: &mut Context<Self>) {
        let listed = HostClient::global(cx).dispatch(
            Op::Thread(ThreadOp::List {
                project_id: None,
                archived: Some(true),
                limit: None,
                before: None,
            }),
            cx,
        );
        let load = cx.spawn(async move |this, cx| {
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
                    crate::kagan::screen::state::Center::Archived(List::Listed(listed)) if listed.is_empty()
                );
                let now_empty = threads.is_empty();
                this.screen.list_archived(threads);
                // The row that had the keyboard is gone; Close is the page's only control left.
                if now_empty && !was_empty {
                    this.archived
                        .update(cx, |page, _| page.focus_on_load = true);
                }
                cx.notify();
            });
        });
        self.archived.update(cx, |page, _| page.load = load);
    }

    pub(super) fn shows_archived(&self) -> bool {
        matches!(
            self.screen.current(),
            crate::kagan::screen::state::Center::Archived(_)
        )
    }

    // The archived set the page lists, borrowed: a frame draws it without a copy.
    fn archived_listed(&self) -> Option<&[Thread]> {
        match self.screen.current() {
            crate::kagan::screen::state::Center::Archived(List::Listed(threads)) => Some(threads),
            _ => None,
        }
    }

    fn delete_archived(
        &mut self,
        action: &crate::kagan::PersonAction,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.archived.update(cx, |page, _| page.deleting = true);
        self.screen.expect_page_question();
        self.run_then_person_only(
            Op::Thread(ThreadOp::DeleteArchived),
            action,
            cx,
            |this, result, window, cx| {
                this.archived.update(cx, |page, _| page.deleting = false);
                if let Ok(OpResult::Text(ref said)) = result {
                    this.show_toast(Toast::said(said.clone()), cx);
                }
                this.finish(result, "delete the archived threads", window, cx);
                this.load_retired(cx);
            },
        );
    }

    // One thread's delete asks its own question, which the page raised, so it opens on Cancel.
    fn delete_thread(
        &mut self,
        id: ThreadId,
        action: &crate::kagan::PersonAction,
        cx: &mut Context<Self>,
    ) {
        self.screen.expect_page_question();
        self.run_then_person_only(
            Op::Thread(ThreadOp::Delete {
                id,
                approval_thread_id: None,
            }),
            action,
            cx,
            |this, result, window, cx| {
                this.finish(result, "delete the thread", window, cx);
                this.load_retired(cx);
            },
        );
    }

    // The page's ring in the order the keyboard walks it: Close, the search, Delete all, then each
    // row's stops (the row, Restore, Delete). A control the frame does not draw or cannot take is
    // not a step: while a delete runs the search and Delete all go, and an empty list draws neither.
    fn ring(&self, cx: &App) -> Vec<FocusHandle> {
        let page = self.archived.read(cx);
        let mut ring = vec![page.close_focus.clone()];
        let listed = self.archived_listed();
        let empty = listed.is_some_and(<[Thread]>::is_empty);
        let freeing = HostClient::global(cx).freeing_space(cx).unwrap_or(false);
        if !freeing && !empty {
            ring.push(page.query.focus_handle(cx));
        }
        if !freeing && !page.deleting && listed.is_some_and(|threads| !threads.is_empty()) {
            ring.push(page.delete_focus.clone());
        }
        ring.extend(page.rows.iter().cloned());
        ring
    }

    fn step_field(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let ring = self.ring(cx);
        if let Some(next) = super::focus_ring::step_if_in_ring(&ring, !forward, window, cx) {
            _ = list::reveal(self, &ring[next], window, cx);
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
            let close = self.archived.read(cx).close_focus.clone();
            window.focus(&close, cx);
        }
        cx.notify();
    }

    // Escape unwinds one layer: a question drawn for this page closes first, and the page stays.
    fn escape_archived(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.close_question_drawer(window, cx) {
            self.close_archived(window, cx);
        }
    }

    fn close_archived(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.shows_archived() {
            self.close_center(cx);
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
    let (query_entity, query, close, focus_on_load, was_empty) = {
        let page = kagan.archived.read(cx);
        (
            page.query.clone(),
            page.query.read(cx).value().trim().to_lowercase(),
            page.close_focus.clone(),
            page.focus_on_load,
            page.was_empty,
        )
    };
    let (listed_now, empty) = match kagan.archived_listed() {
        Some(threads) => (true, threads.is_empty()),
        None => (false, false),
    };
    let freeing = HostClient::global(cx).freeing_space(cx).unwrap_or(false);
    let opened = listed_now && focus_on_load;
    if opened {
        kagan
            .archived
            .update(cx, |page, _| page.focus_on_load = false);
        let target = if empty {
            close.clone()
        } else {
            query_entity.focus_handle(cx)
        };
        window.focus(&target, cx);
    }
    if listed_now {
        // A search or a row that held the keyboard was just removed; the page's one control left
        // is Close. `window.focused` can still name the removed handle, so the count decides.
        if empty && !was_empty && !opened {
            window.focus(&close, cx);
        }
        kagan.archived.update(cx, |page, _| page.was_empty = empty);
    }
    let listed = kagan.archived_listed();
    let count = listed.map_or(0, <[Thread]>::len);
    let body = list::body(kagan, &query, listed, window, cx);
    let rows = list::stops(kagan);
    kagan.archived.update(cx, |page, _| page.rows = rows);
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
                    .ui_observe_as(Facts::input("Search archived threads", &query_entity, cx))
                    .child(
                        Input::new(&query_entity)
                            .text_size(gpui::px(crate::theme::type_body(cx)))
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
    let scroll = &kagan.archived.read(cx).scroll;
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

fn archived_count(count: usize) -> String {
    if count == 1 {
        "1 thread".to_owned()
    } else {
        format!("{count} threads")
    }
}

// The page's one delete. It names every archived thread, so the person reads the count before the
// question asks. It reads Deleting… only once the delete runs, and takes no input while either runs.
fn delete_control(kagan: &Kagan, cx: &mut Context<Kagan>) -> AnyElement {
    let freeing = HostClient::global(cx).freeing_space(cx).unwrap_or(false);
    let page = kagan.archived.read(cx);
    let busy = page.deleting || freeing;
    let focus = page.delete_focus.clone();
    let label: SharedString = if freeing {
        "Deleting…".into()
    } else {
        let count = kagan.archived_listed().map_or(0, <[Thread]>::len);
        format!("Delete all {count}…").into()
    };
    let mut delete = crate::design::Button::secondary("archived-delete", label)
        .focus(&focus)
        .on_click(cx.listener(|this, _, window, cx| {
            crate::kagan::person::with_person_action(|action| {
                this.delete_archived(action, window, cx);
            });
        }));
    if busy {
        delete = delete.disabled("Deleting archived threads").skip_tab();
    }
    delete.into_any_element()
}

fn action_row(kagan: &Kagan, cx: &mut Context<Kagan>) -> AnyElement {
    let freeing = HostClient::global(cx).freeing_space(cx).unwrap_or(false);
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
        .py(px(space(SpaceStep::Sm, cx)))
        .type_caption(cx)
        .text_color(cx.theme().muted_foreground)
        .child(text)
        .into_any_element()
}

mod list;
mod row;
pub(super) mod state;
#[cfg(test)]
#[path = "archived_test.rs"]
mod tests;
