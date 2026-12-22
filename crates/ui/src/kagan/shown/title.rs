use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AppContext as _, Context, DismissEvent, Entity, Focusable as _,
    InteractiveElement as _, IntoElement, ParentElement as _, Styled as _, Window, div, px,
};
use kg_domain::{Op, Thread, ThreadNotify, ThreadOp};
use kg_kit::component::h_flex;
use kg_kit::component::input::{Escape, Input, InputEvent, InputState};
use kg_kit::component::menu::{PopupMenu, PopupMenuItem};

use super::super::Kagan;
use super::super::controls::{
    MenuKey, bound_strokes, dispatch, menu_item_with_keys, menu_popup, reported, state_mark, tip,
};
use super::thread_menu_with_head;
use crate::design::{IconButton, SpaceStep, space};
use crate::kagan::actions::{RenameThread, StopThread, ThreadActions};
use crate::kagan::shown::state::ThreadPick;
use crate::theme::{SpaceScale as _, TypeScale as _};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

impl Kagan {
    pub(in crate::kagan) fn open_thread_actions(
        &mut self,
        _: &ThreadActions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.title.menu.is_some() {
            return;
        }
        // Settings covers the terminal, so a thread only has a menu when it is visibly shown.
        let Some(thread) = self.shown_open_thread(cx) else {
            self.say("Open a thread first.", cx);
            return;
        };
        self.sidebar
            .update(cx, |sidebar, _| sidebar.close_row_menu());
        let kagan = cx.entity().downgrade();
        let id = thread.id.clone();
        let menu_thread = thread.id.clone();
        let focus = self.focus.clone();
        let header_commands = crate::kagan::header::top(cx);
        let menu_commands = crate::kagan::header::menu_rows(&thread.id, cx);
        let stop = thread.status.running();
        let stop_label = if thread.link == kg_domain::Link::Acp {
            "Stop agent"
        } else {
            "Stop"
        };
        let parent_id = thread.parent_thread_id.clone();
        let parent_title = parent_id
            .as_ref()
            .and_then(|parent| self.record(parent, cx))
            .map(|parent| parent.title.clone());
        let pick = move |pick, window: &mut Window, cx: &mut App| {
            _ = kagan.update(cx, |kagan, cx| kagan.thread_pick(&id, pick, window, cx));
        };
        let height = crate::theme::row_height(cx);
        let head_focus = focus.clone();
        let stop_pick = pick.clone();
        let head = move |menu: PopupMenu, cx: &mut App| {
            let height = crate::theme::row_height(cx);
            let gap = crate::theme::space(crate::theme::SpaceStep::Lg, cx);
            let mut rows: Vec<PopupMenuItem> = Vec::new();
            if stop {
                let key = MenuKey::new(&bound_strokes(&StopThread, cx), cx);
                let on_stop = stop_pick.clone();
                rows.push(
                    PopupMenuItem::element(move |_, _| {
                        menu_item_with_keys(
                            "thread-stop",
                            stop_label,
                            key.clone(),
                            height,
                            gap,
                            None,
                        )
                    })
                    .on_click(move |_, window, cx| on_stop(ThreadPick::Stop, window, cx)),
                );
            }
            let has_header = !header_commands.is_empty();
            if stop && has_header {
                rows.push(PopupMenuItem::separator());
            }
            rows.extend(
                header_commands
                    .into_iter()
                    .map(|command| crate::kagan::header::menu_item(&command, &menu_thread, cx)),
            );
            let has_top = stop || has_header;
            let menu = rows.into_iter().fold(menu, PopupMenu::item);
            let menu = if has_top { menu.separator() } else { menu };
            menu.action_context(head_focus)
        };
        let menu = thread_menu_with_head(
            &thread,
            pick.clone(),
            head,
            move |menu| {
                let menu = crate::kagan::parent::section(
                    menu,
                    parent_id.clone(),
                    parent_title.clone(),
                    height,
                    pick.clone(),
                );
                menu_commands
                    .into_iter()
                    .fold(menu, |menu, row| menu.separator().item(row))
            },
            window,
            cx,
        );
        self.show_title_menu(menu, window, cx);
    }

    fn show_title_menu(
        &mut self,
        menu: Entity<PopupMenu>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dismiss = cx.subscribe_in(&menu, window, |this, _, _: &DismissEvent, window, cx| {
            this.close_thread_actions(window, cx);
        });
        menu.read(cx).focus_handle(cx).focus(window, cx);
        self.title.menu = Some((menu, dismiss));
        cx.notify();
    }

    pub(in crate::kagan) fn dismiss_thread_menus(&mut self, cx: &mut Context<Self>) {
        self.title.menu = None;
        self.sidebar
            .update(cx, |sidebar, _| sidebar.close_row_menu());
    }

    pub(in crate::kagan) fn close_thread_actions(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.title.menu = None;
        self.focus_work(window, cx);
        cx.notify();
    }

    pub(in crate::kagan) fn begin_rename(
        &mut self,
        _: &RenameThread,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(thread) = self.shown_open_thread(cx) else {
            self.say("Open a thread first.", cx);
            return;
        };
        self.dismiss_thread_menus(cx);
        let title = thread.title.clone();
        let input = cx.new(|cx| InputState::new(window, cx).default_value(title));
        input.update(cx, |input, cx| input.select_all(window, cx));
        let watch = cx.subscribe_in(
            &input,
            window,
            |this, input, event, window, cx| match event {
                InputEvent::PressEnter { .. } => this.commit_rename(input, window, cx),
                InputEvent::Blur => {
                    cx.spawn(async move |this, cx| {
                        _ = this.update(cx, Kagan::cancel_rename);
                    })
                    .detach();
                }
                InputEvent::Change | InputEvent::Focus => {}
            },
        );
        window.focus(&input.focus_handle(cx), cx);
        self.title.rename = Some(input);
        self.title.rename_watch = Some(watch);
        cx.notify();
    }

    fn commit_rename(
        &mut self,
        input: &Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.shown_thread(cx) else {
            return;
        };
        let title = input.read(cx).value().to_string();
        self.title.rename = None;
        self.focus_work(window, cx);
        cx.notify();
        cx.spawn(async move |this, cx| {
            _ = this.update(cx, |this, _| this.title.rename_watch = None);
        })
        .detach();
        self.run_then(
            Op::Thread(ThreadOp::Rename { id, title }),
            cx,
            |this, result, _, cx| {
                this.note = match result {
                    Ok(_) => None,
                    Err(error) => Some(format!("Could not rename the thread: {error}").into()),
                };
                cx.notify();
            },
        );
    }

    pub(in crate::kagan) fn close_rename(&mut self) {
        self.title.rename = None;
        self.title.rename_watch = None;
    }

    fn cancel_rename(&mut self, cx: &mut Context<Self>) {
        if self.title.rename.is_none() {
            return;
        }
        self.close_rename();
        cx.notify();
    }

    fn cancel_rename_to_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.title.rename.is_none() {
            return;
        }
        self.close_rename();
        self.focus_work(window, cx);
        cx.notify();
    }

    // A click on the title does not start a rename.
    pub(in crate::kagan) fn title_line(
        &self,
        thread: &Thread,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(input) = &self.title.rename else {
            let title = div()
                .id("thread-title")
                .ui_container()
                .flex_initial()
                .min_w_0()
                .text_ellipsis()
                .type_body(cx)
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(thread.title.clone());
            if thread.notify != ThreadNotify::Muted {
                return title.into_any_element();
            }
            return h_flex()
                .flex_initial()
                .min_w_0()
                .gap(px(space(SpaceStep::Xs, cx)))
                .child(title)
                .child(state_mark(
                    "title-muted".into(),
                    kg_kit::icons::IconName::BellMinus,
                    "Notifications muted",
                    cx,
                ))
                .into_any_element();
        };
        div()
            .id("thread-title-input")
            .flex_1()
            .min_w_0()
            .key_context("ThreadTitle")
            .on_action(cx.listener(|this, _: &Escape, window, cx| {
                this.cancel_rename_to_terminal(window, cx);
            }))
            .ui_observe_as(Facts::input("Thread title", input, cx))
            .child(Input::new(input).text_size(gpui::px(crate::theme::type_body(cx))))
            .into_any_element()
    }

    fn actions_trigger(&self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = crate::design::tab_stop(window, cx, "thread-actions-focus");
        div()
            .relative()
            .child(reported(
                "thread-actions-trigger",
                Facts {
                    focus: Some(focus.clone()),
                    ..Facts::button("Thread actions")
                },
                IconButton::new(
                    "thread-actions-control",
                    kg_kit::icons::IconName::Ellipsis,
                    "Thread actions",
                )
                .tooltip(tip("Thread actions", &ThreadActions, cx))
                .focus(&focus)
                .on_click(dispatch(ThreadActions)),
            ))
            .when_some(self.title.menu.as_ref(), |wrap, (menu, _)| {
                wrap.child(menu_popup(
                    menu,
                    "thread-menu-layer",
                    "popup-menu",
                    "Thread actions",
                ))
            })
    }

    pub(in crate::kagan) fn thread_controls(
        &self,
        thread: &Thread,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let archived = thread.archived_at.is_some();
        h_flex()
            .gap_sm(cx)
            .when(!archived, |header| {
                header
                    .children(crate::kagan::header::pinned(&thread.id, window, cx))
                    .child(self.actions_trigger(window, cx))
            })
            .when(self.title.move_card.is_some(), |header| {
                header.child(self.move_card_element(window, cx))
            })
            .when(self.title.parent_card.is_some(), |header| {
                header.child(self.parent_card_element(window, cx))
            })
            .when(archived, |header| {
                let focus = crate::design::tab_stop(window, cx, "restore-focus");
                header.child(
                    crate::design::Button::quiet("restore", "Restore")
                        .focus(&focus)
                        .on_click(cx.listener(|this, _, window, cx| this.restore(window, cx))),
                )
            })
            .into_any_element()
    }
}
