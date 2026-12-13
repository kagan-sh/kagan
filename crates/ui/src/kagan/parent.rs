use std::collections::BTreeSet;

use gpui_kit::component::input::InputEvent;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, h_flex};
use gpui_kit::{
    Anchor, AnyElement, App, Context, Edges, ElementId, FocusHandle, InteractiveElement as _,
    IntoElement as _, ParentElement as _, Role, StatefulInteractiveElement as _, Styled as _,
    Window, anchored, deferred, div, px,
};
use kg_domain::{MAX_THREAD_HIERARCHY_DEPTH, Op, Thread, ThreadId, ThreadOp, Visibility};

use super::Kagan;
use super::controls::{control, menu_item};
use super::search::{CardAction, SearchCard};
use super::shown::ThreadPick;
use crate::design::fixed;
use crate::theme::TypeScale as _;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

pub(crate) fn eligible_parents(current: &Thread, threads: &[Thread]) -> Vec<Thread> {
    let below = subtree_depth(threads, &current.id);
    let mut eligible: Vec<Thread> = threads
        .iter()
        .filter(|thread| {
            thread.project_id == current.project_id
                && thread.archived_at.is_none()
                && thread.visibility == Visibility::Visible
                && thread.id != current.id
                && current.parent_thread_id.as_ref() != Some(&thread.id)
                && !is_descendant(threads, &thread.id, &current.id)
                && chain_depth(threads, &thread.id) + below <= MAX_THREAD_HIERARCHY_DEPTH
        })
        .cloned()
        .collect();
    let parents: BTreeSet<&ThreadId> = threads
        .iter()
        .filter_map(|thread| thread.parent_thread_id.as_ref())
        .collect();
    eligible.sort_by_key(|thread| !parents.contains(&thread.id));
    eligible
}

fn is_descendant(threads: &[Thread], id: &ThreadId, ancestor: &ThreadId) -> bool {
    let mut next = threads
        .iter()
        .find(|thread| &thread.id == id)
        .and_then(|thread| thread.parent_thread_id.as_ref());
    let mut guard = threads.len();
    while let Some(parent) = next {
        if parent == ancestor {
            return true;
        }
        next = threads
            .iter()
            .find(|thread| &thread.id == parent)
            .and_then(|thread| thread.parent_thread_id.as_ref());
        guard = guard.saturating_sub(1);
        if guard == 0 {
            break;
        }
    }
    false
}

fn chain_depth(threads: &[Thread], id: &ThreadId) -> usize {
    let mut depth = 1;
    let mut next = threads
        .iter()
        .find(|thread| &thread.id == id)
        .and_then(|thread| thread.parent_thread_id.as_ref());
    let mut guard = threads.len();
    while let Some(parent) = next {
        depth += 1;
        next = threads
            .iter()
            .find(|thread| &thread.id == parent)
            .and_then(|thread| thread.parent_thread_id.as_ref());
        guard = guard.saturating_sub(1);
        if guard == 0 {
            break;
        }
    }
    depth
}

fn subtree_depth(threads: &[Thread], id: &ThreadId) -> usize {
    threads
        .iter()
        .filter(|thread| thread.parent_thread_id.as_ref() == Some(id))
        .map(|thread| subtree_depth(threads, &thread.id))
        .max()
        .map_or(1, |below| below + 1)
}

pub(super) fn section(
    menu: PopupMenu,
    parent_id: Option<ThreadId>,
    parent_title: Option<String>,
    height: f32,
    on_pick: impl Fn(ThreadPick, &mut Window, &mut App) + Clone + 'static,
) -> PopupMenu {
    let menu = super::shown::menu_group(menu.separator(), "thread-menu-parent", "Parent", height);
    let Some(parent) = parent_id else {
        let attach = on_pick.clone();
        return menu.item(
            PopupMenuItem::element(move |_, _| {
                menu_item("thread-parent-attach", "Attach to parent…")
            })
            .on_click(move |_, window, cx| attach(ThreadPick::AttachParent, window, cx)),
        );
    };
    let title = parent_title.unwrap_or_else(|| parent.to_string());
    let opener = parent.clone();
    let open = on_pick.clone();
    let detach = on_pick.clone();
    let detach_row = detach.clone();
    let change = on_pick;
    menu.item(
        PopupMenuItem::element(move |_, _| {
            let detach = detach.clone();
            let tip = title.clone();
            h_flex()
                .w_full()
                .items_center()
                .child(
                    div()
                        .id(ElementId::Name("thread-parent-open".into()))
                        .flex_1()
                        .min_w_0()
                        .max_w(px(fixed::MENU_LABEL))
                        .overflow_hidden()
                        .text_ellipsis()
                        .tooltip(move |window, cx| {
                            gpui_kit::component::tooltip::Tooltip::new(tip.clone())
                                .build(window, cx)
                        })
                        .ui_observe_as(Facts {
                            role: Role::MenuItem,
                            ..Facts::button(title.clone())
                        })
                        .child(title.clone()),
                )
                .child(
                    div()
                        .id(ElementId::Name("thread-parent-detach".into()))
                        .ui_observe_as(Facts::button("Detach from parent"))
                        .child(
                            crate::design::IconButton::new(
                                "thread-parent-detach-button",
                                gpui_kit::assets::IconName::X,
                                "Detach from parent",
                            )
                            .skip_tab()
                            .on_click(move |_, window, cx| {
                                cx.stop_propagation();
                                detach(ThreadPick::DetachParent, window, cx);
                            }),
                        ),
                )
        })
        .on_click(move |_, window, cx| open(ThreadPick::OpenParent(opener.clone()), window, cx)),
    )
    .item(
        PopupMenuItem::element(move |_, _| menu_item("thread-parent-change", "Change parent…"))
            .on_click(move |_, window, cx| change(ThreadPick::AttachParent, window, cx)),
    )
    .item(
        PopupMenuItem::element(move |_, _| {
            menu_item("thread-parent-detach-item", "Detach from parent")
        })
        .on_click(move |_, window, cx| detach_row(ThreadPick::DetachParent, window, cx)),
    )
}

pub(super) struct ParentCard {
    thread: ThreadId,
    title: String,
    card: SearchCard<Thread>,
    back: Option<FocusHandle>,
}

fn parent_match(thread: &Thread, needle: &str) -> bool {
    thread.title.to_lowercase().contains(needle)
}

impl Kagan {
    pub(super) fn open_parent_picker_for(
        &mut self,
        thread: &Thread,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let back = self.card_return(thread, window, cx);
        self.dismiss_thread_menus(cx);
        self.title.move_card = None;
        let mut card =
            SearchCard::new(
                "Search threads",
                window,
                cx,
                |this, event, window, cx| match event {
                    InputEvent::Change => this.parent_card_search(cx),
                    InputEvent::PressEnter { .. } => this.parent_card_pick(window, cx),
                    InputEvent::Focus | InputEvent::Blur => {}
                },
            );
        card.search.set_all(
            eligible_parents(thread, &self.sidebar.read(cx).listing.threads),
            parent_match,
        );
        card.focus(window, cx);
        self.title.parent_card = Some(ParentCard {
            thread: thread.id.clone(),
            title: thread.title.clone(),
            card,
            back,
        });
        cx.notify();
    }

    fn parent_card_search(&mut self, cx: &mut Context<Self>) {
        let Some(card) = self.title.parent_card.as_mut() else {
            return;
        };
        card.card.apply_query(parent_match, cx);
        cx.notify();
    }

    fn parent_card_cursor(&mut self, step: isize, cx: &mut Context<Self>) {
        let Some(card) = self.title.parent_card.as_mut() else {
            return;
        };
        card.card.step(step);
        cx.notify();
    }

    fn parent_card_pick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(card) = self.title.parent_card.as_ref() else {
            return;
        };
        let Some(parent) = card.card.search.selected().map(|thread| thread.id.clone()) else {
            return;
        };
        let id = card.thread.clone();
        self.close_parent_card(window, cx);
        self.set_thread_parent(&id, Some(parent), cx);
    }

    fn parent_card_click(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(card) = self.title.parent_card.as_mut() {
            card.card.search.cursor = index;
        }
        self.parent_card_pick(window, cx);
    }

    pub(super) fn close_parent_card(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(card) = self.title.parent_card.take() else {
            return;
        };
        match card.back {
            Some(back) => window.focus(&back, cx),
            None => self.focus_work(window, cx),
        }
        cx.notify();
    }

    pub(super) fn set_thread_parent(
        &self,
        id: &ThreadId,
        parent: Option<ThreadId>,
        cx: &mut Context<Self>,
    ) {
        self.run_then(
            Op::Thread(ThreadOp::SetParent {
                id: id.clone(),
                parent_thread_id: parent,
            }),
            cx,
            move |this, result, window, cx| match result {
                Ok(_) => {
                    this.note = None;
                    this.refresh(window, cx);
                }
                Err(error) => this.finish(Err(error), "change the parent", window, cx),
            },
        );
    }

    pub(super) fn parent_card_element(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(card) = self.title.parent_card.as_ref() else {
            return div().into_any_element();
        };
        let muted = cx.theme().muted_foreground;
        let rows = Self::parent_card_rows(card, cx);
        let heading = format!("Attach “{}” under…", card.title);
        let tip = card.title.clone();
        let card = crate::design::popover::card(
            "thread-parent-card",
            crate::design::popover::Width::At(crate::design::popover::NARROW),
            cx,
        )
        .ui_container()
        .gap(px(crate::theme::space(crate::theme::SpaceStep::Sm, cx)))
        .capture_key_down(
            cx.listener(|this, event: &gpui_kit::KeyDownEvent, window, cx| {
                match CardAction::from_key(event.keystroke.key.as_str()) {
                    Some(CardAction::Step(delta)) => this.parent_card_cursor(delta, cx),
                    Some(CardAction::Close) => this.close_parent_card(window, cx),
                    _ => return,
                }
                cx.stop_propagation();
            }),
        )
        .on_mouse_down_out(
            cx.listener(|this, _: &gpui_kit::MouseDownEvent, window, cx| {
                this.close_parent_card(window, cx);
            }),
        )
        .child(control(
            ElementId::Name("thread-parent-heading".into()),
            Facts::label(heading.clone(), heading),
            h_flex()
                .w_full()
                .min_w_0()
                .ui_container()
                .type_title(cx)
                .child(div().flex_shrink_0().child("Attach “"))
                .child(
                    div()
                        .id("thread-parent-title")
                        .min_w_0()
                        .text_ellipsis()
                        .tooltip(move |window, cx| {
                            gpui_kit::component::tooltip::Tooltip::new(tip.clone())
                                .build(window, cx)
                        })
                        .child(super::shown::heading_title(&card.title)),
                )
                .child(div().flex_shrink_0().child("” under…")),
        ))
        .child(crate::design::search_field(
            "thread-parent-search",
            "Search threads",
            &card.card.input,
            window,
            cx,
        ))
        .child(rows)
        .child(
            h_flex()
                .w_full()
                .items_center()
                .gap(px(crate::theme::space(crate::theme::SpaceStep::Sm, cx)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .type_caption(cx)
                        .text_color(muted)
                        .child("Only threads in this project are listed."),
                )
                .child(crate::design::Keycap::new("thread-parent-esc", "esc")),
        );
        div()
            .absolute()
            .bottom_0()
            .right_0()
            .w_0()
            .h_0()
            .child(deferred(
                anchored()
                    .anchor(Anchor::TopRight)
                    .snap_to_window_with_margin(Edges::all(px(crate::theme::space(
                        crate::theme::SpaceStep::Sm,
                        cx,
                    ))))
                    .child(card),
            ))
            .into_any_element()
    }

    fn parent_card_rows(card: &ParentCard, cx: &mut Context<Self>) -> AnyElement {
        let rows: Vec<AnyElement> = card
            .card
            .search
            .matches
            .iter()
            .enumerate()
            .map(|(index, thread)| {
                let label = thread.title.clone();
                let title = div()
                    .id(ElementId::Name(
                        format!("thread-parent-{}-label", thread.id.0).into(),
                    ))
                    .ui_container()
                    .max_w(px(fixed::MOVE_NAME))
                    .min_w_0()
                    .text_ellipsis()
                    .child(label.clone());
                let row =
                    crate::design::Row::new(format!("thread-parent-{}-row", thread.id.0), title)
                        .selected(index == card.card.search.cursor)
                        .build(cx)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.parent_card_click(index, window, cx);
                        }));
                control(
                    ElementId::Name(format!("thread-parent-{}", thread.id.0).into()),
                    Facts {
                        selected: Some(index == card.card.search.cursor),
                        ..Facts::button(label)
                    },
                    row,
                )
                .into_any_element()
            })
            .collect();
        let rows = if rows.is_empty() {
            vec![crate::design::popover::empty_row(
                "thread-parent-empty",
                "Threads",
                empty_parents(&card.card.search.query),
                cx,
            )]
        } else {
            rows
        };
        crate::design::popover::scrolled_list(
            "thread-parent-rows",
            &card.card.scroll,
            px(crate::design::ROW_ONE_LINE * 8.),
            rows,
            cx.theme().popover,
            cx,
        )
        .into_any_element()
    }
}

fn empty_parents(query: &str) -> String {
    if query.is_empty() {
        "No other thread matches.".to_owned()
    } else {
        format!("No thread matches “{query}”. Clear the search to see them all.")
    }
}
