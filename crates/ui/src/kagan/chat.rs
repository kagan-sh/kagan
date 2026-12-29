use crate::kagan::chat::view::ComposerMenu;

use gpui::App;
use kg_domain::ThreadId;

pub(crate) use kg_ui_shared::chat::{kind, part};

mod above {
    use super::body;
    use super::kind;
    use super::work;
    use crate::design::{SpaceStep, space};
    use crate::kagan::chat::view::{Cards, ChatRequest, ChatView};
    use crate::theme::{Tone, TypeScale as _, control_height};
    use crate::ui_observe::UiObserveExt as _;
    use crate::ui_registry::Facts;
    use gpui::{
        AnyElement, App, Context, ElementId, InteractiveElement as _, IntoElement,
        ParentElement as _, Render, Role, SharedString, StatefulInteractiveElement as _,
        Styled as _, WeakEntity, Window, div, px,
    };
    use kg_domain::{PlanEntry, PlanStatus, ThreadId};
    use kg_kit::component::ActiveTheme as _;
    use kg_kit::component::tooltip::Tooltip;
    use kg_kit::component::{Icon, Sizable as _, h_flex, v_flex};
    use kg_kit::icons::IconName;
    use std::collections::BTreeSet;
    use std::rc::Rc;
    impl Cards {
        pub(super) fn new(chat: WeakEntity<ChatView>) -> Self {
            Self {
                open: BTreeSet::new(),
                children: Vec::new(),
                plan: None,
                chat,
            }
        }
        pub(super) fn has_cards(&self) -> bool {
            !self.children.is_empty() || self.plan.is_some()
        }
        pub(super) fn set_children(
            &mut self,
            children: Vec<(ThreadId, SharedString)>,
            cx: &mut Context<Self>,
        ) {
            if self.children != children {
                self.children = children;
                cx.notify();
            }
        }
        pub(super) fn set_plan(
            &mut self,
            plan: Option<(u64, Vec<PlanEntry>)>,
            cx: &mut Context<Self>,
        ) {
            if self.plan != plan {
                self.plan = plan;
                cx.notify();
            }
        }
        fn stack(&self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
            let mut cards = Vec::new();
            if !self.children.is_empty() {
                let open = self.open.contains("chat-card-children");
                let body = open.then(|| children_body(self, window, cx));
                cards.push(
                    card(
                        Head {
                            id: "chat-card-children",
                            icon: IconName::Users,
                            name: "Active child threads",
                            detail: self.children.len().to_string().into(),
                            open,
                        },
                        body,
                        window,
                        cx,
                    )
                    .into_any_element(),
                );
            }
            if let Some((id, entries)) = &self.plan {
                let done = entries
                    .iter()
                    .filter(|entry| entry.status == PlanStatus::Completed)
                    .count();
                let detail = format!("{done} of {} done", entries.len());
                let open = self.open.contains("chat-card-plan");
                let body = open.then(|| {
                    div()
                        .id("chat-card-plan-body")
                        .px(px(space(SpaceStep::Sm, cx)))
                        .pb(px(space(SpaceStep::Sm, cx)))
                        .ui_container()
                        .child(body::plan_body(*id, entries, cx))
                        .into_any_element()
                });
                cards.push(
                    card(
                        Head {
                            id: "chat-card-plan",
                            icon: IconName::ListChecks,
                            name: "Plan",
                            detail: detail.into(),
                            open,
                        },
                        body,
                        window,
                        cx,
                    )
                    .into_any_element(),
                );
            }
            cards
        }
    }
    impl Render for Cards {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            v_flex()
                .w_full()
                .gap(px(space(SpaceStep::Sm, cx)))
                .children(self.stack(window, cx))
        }
    }
    fn children_body(view: &Cards, window: &mut Window, cx: &mut Context<Cards>) -> AnyElement {
        let rows: Vec<AnyElement> = view
            .children
            .iter()
            .map(|(id, title)| {
                let busy = crate::HostClient::global(cx)
                    .thread_state(id, cx)
                    .is_some_and(|(_, busy)| busy);
                let row = ElementId::Name(format!("chat-card-child-{}", id.0).into());
                let focus = crate::design::tab_stop(window, cx, row.clone());
                let open_name = format!("Open {title}");
                let tip = title.clone();
                let child = id.clone();
                let chat = view.chat.clone();
                h_flex()
                    .id(row)
                    .track_focus(&focus)
                    .h(px(control_height(cx)))
                    .gap(px(space(SpaceStep::Sm, cx)))
                    .px(px(space(SpaceStep::Sm, cx)))
                    .items_center()
                    .rounded(cx.theme().radius)
                    .hover(|line| line.bg(cx.theme().list_hover))
                    .focus_visible(|line| line.border_1().border_color(cx.theme().ring))
                    .type_caption(cx)
                    .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                    .ui_observe_as(Facts {
                        focus: Some(focus),
                        ..Facts::button(open_name)
                    })
                    .on_click(move |_, _, cx| {
                        _ = chat.update(cx, |_, cx| cx.emit(ChatRequest::Select(child.clone())));
                    })
                    .child(if busy {
                        Tone::Busy.mark(cx)
                    } else {
                        Tone::Idle.mark(cx)
                    })
                    .child(div().min_w_0().text_ellipsis().child(title.clone()))
                    .into_any_element()
            })
            .collect();
        v_flex()
            .id("chat-card-children-body")
            .pb(px(space(SpaceStep::Xs, cx)))
            .ui_container()
            .children(rows)
            .into_any_element()
    }
    struct Head {
        id: &'static str,
        icon: IconName,
        name: &'static str,
        detail: SharedString,
        open: bool,
    }
    fn card(
        head: Head,
        body: Option<AnyElement>,
        window: &mut Window,
        cx: &mut Context<Cards>,
    ) -> gpui::Div {
        let id = ElementId::Name(head.id.into());
        let focus = crate::design::tab_stop(window, cx, ElementId::Name(head.id.into()));
        let muted = cx.theme().muted_foreground;
        let value = format!(
            "{}, {}",
            kind::pick(head.open, "expanded", "collapsed"),
            head.detail
        );
        let view = cx.weak_entity();
        let toggle: Rc<dyn Fn(&mut App)> = Rc::new(move |cx| flip(&view, head.id, cx));
        v_flex()
            .border_1()
            .border_color(cx.theme().border)
            .rounded(cx.theme().radius)
            .bg(cx.theme().secondary)
            .child(
                work::disclosure(id, &focus, toggle, cx)
                    .ui_observe_as(Facts {
                        role: Role::Button,
                        name: head.name.into(),
                        value: Some(value.into()),
                        disabled: false,
                        selected: Some(head.open),
                        focus: Some(focus.clone()),
                        hint: None,
                    })
                    .h(px(control_height(cx)))
                    .flex()
                    .gap(px(space(SpaceStep::Sm, cx)))
                    .px(px(space(SpaceStep::Sm, cx)))
                    .items_center()
                    .border_1()
                    .border_color(gpui::transparent_black())
                    .text_color(if head.open {
                        cx.theme().foreground
                    } else {
                        muted
                    })
                    .child(work::chevron(head.open, cx))
                    .child(Icon::new(head.icon).xsmall().text_color(muted))
                    .child(
                        div()
                            .id(ElementId::Name(format!("{}-title", head.id).into()))
                            .ui_container()
                            .type_caption(cx)
                            .child(head.name),
                    )
                    .child(div().flex_1())
                    .child(div().type_caption(cx).text_color(muted).child(head.detail)),
            )
            .children(body.map(|body| {
                div()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .child(body)
            }))
    }
    fn flip(cards: &WeakEntity<Cards>, id: &'static str, cx: &mut App) {
        _ = cards.update(cx, |cards, cx| {
            if !cards.open.remove(id) {
                cards.open.insert(id);
            }
            cx.notify();
        });
    }
}
mod actions {
    use super::draft;
    use crate::design::note::ComposerNote;
    use crate::kagan::Kagan;
    use crate::kagan::chat::composer::history;
    use crate::kagan::chat::view::{ActivePopover, ChatView, ComposerMenu};
    use crate::kagan::toast::state::Toast;
    use gpui::{Context, Focusable as _, Window};
    use kg_domain::{Attachment, Op, ThreadOp};
    use kg_kit::component::input::InputEvent;
    type Done = Box<
        dyn for<'a> FnOnce(
            &mut ChatView,
            Result<kg_domain::OpResult, kg_domain::OpError>,
            &mut Window,
            &mut Context<'a, ChatView>,
        ),
    >;
    impl ChatView {
        pub(super) fn picker(&self) -> Option<&crate::kagan::chat::picker::state::Picker> {
            match &self.popover {
                Some(ActivePopover::Picker(p)) => Some(p),
                _ => None,
            }
        }
        pub(super) fn picker_mut(
            &mut self,
        ) -> Option<&mut crate::kagan::chat::picker::state::Picker> {
            match &mut self.popover {
                Some(ActivePopover::Picker(p)) => Some(p),
                _ => None,
            }
        }
        pub(super) fn open_composer_menu(&mut self, menu: ComposerMenu, cx: &mut Context<Self>) {
            self.popover = Some(ActivePopover::Composer(menu));
            cx.notify();
        }
        pub(super) fn close_composer_menu(&mut self, cx: &mut Context<Self>) {
            if matches!(self.popover, Some(ActivePopover::Composer(_))) {
                self.popover = None;
                cx.notify();
            }
        }
        pub(in crate::kagan) fn close_panels(
            &mut self,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            let Some(old) = self.popover.take() else {
                return;
            };
            if matches!(old, ActivePopover::Option(_) | ActivePopover::Project(_)) {
                window.focus(&self.prompt.read(cx).focus_handle(cx), cx);
            }
            cx.notify();
        }
        pub(super) fn prompt_event(
            &mut self,
            event: &InputEvent,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            if matches!(event, InputEvent::Change) {
                self.notice = None;
                let text = self.prompt.read(cx).value().to_string();
                let entries = history::entries(&self.transcript.rows);
                if self.history.changed(&text, &entries) {
                    cx.notify();
                }
                draft::text(&self.thread, text, cx);
                self.track_picker(cx);
            }
            match event {
                InputEvent::PressEnter {
                    shift: false,
                    secondary: false,
                } => self.submit(window, cx),
                InputEvent::PressEnter {
                    shift: false,
                    secondary: true,
                } => self.steer_draft(window, cx),
                _ => {}
            }
            self.sync_placeholder(window, cx);
        }
        pub(super) fn run(
            &mut self,
            op: Op,
            window: &mut Window,
            cx: &mut Context<Self>,
            done: impl FnOnce(
                &mut Self,
                Result<kg_domain::OpResult, kg_domain::OpError>,
                &mut Window,
                &mut Context<Self>,
            ) + 'static,
        ) {
            let sent = self
                .sending
                .is_none()
                .then(|| crate::kagan::dispatch::send(op, cx));
            self.await_run(sent, window, cx, Box::new(done));
        }
        pub(super) fn await_run(
            &mut self,
            sent: Option<gpui::Task<Result<kg_domain::OpResult, kg_domain::OpError>>>,
            window: &mut Window,
            cx: &mut Context<Self>,
            done: Done,
        ) {
            let Some(sent) = sent else {
                return;
            };
            self.sending = Some(cx.spawn_in(window, async move |this, cx| {
                let result = sent.await;
                _ = this.update_in(cx, |this, window, cx| {
                    this.sending = None;
                    done(this, result, window, cx);
                    this.sync_placeholder(window, cx);
                    cx.notify();
                });
            }));
        }
        pub(super) fn composition(
            &mut self,
            cx: &mut Context<Self>,
        ) -> Option<(String, Vec<Attachment>)> {
            let text = self.prompt.read(cx).value().trim().to_owned();
            let mut attachments = self.attachments();
            attachments.extend(self.mention_attachments(cx));
            if text.is_empty() && attachments.is_empty() {
                self.notice = Some(ComposerNote::hint("Type a prompt or add a file."));
                cx.notify();
                return None;
            }
            Some((text, attachments))
        }
        pub(super) fn clear_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            self.notice = None;
            self.history.reset();
            self.prompt
                .update(cx, |prompt, cx| prompt.set_value("", window, cx));
            self.clear_attachments(cx);
            self.thread_refs.clear();
            draft::clear(&self.thread, cx);
            self.sync_placeholder(window, cx);
        }
        pub(super) fn history_key(
            &mut self,
            keystroke: &gpui::Keystroke,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) -> bool {
            let key = keystroke.key.as_str();
            if !matches!(key, "up" | "down") {
                return false;
            }
            let (text, selection) = {
                let prompt = self.prompt.read(cx);
                if !prompt.is_editable()
                    || prompt.is_composing()
                    || !prompt.focus_handle(cx).is_focused(window)
                {
                    return false;
                }
                (prompt.value().to_string(), prompt.selected_range())
            };
            let entries = history::entries(&self.transcript.rows);
            let modifiers = keystroke.modifiers;
            let snapshot = history::Snapshot {
                text: &text,
                selection,
                entries: &entries,
                modified: modifiers.shift
                    || modifiers.alt
                    || modifiers.control
                    || modifiers.platform,
                menu_open: self.popover.is_some(),
            };
            let recalled = if key == "up" {
                self.history.up(&snapshot)
            } else {
                self.history.down(&snapshot)
            };
            let Some(recalled) = recalled else {
                return false;
            };
            let end = recalled.len();
            self.prompt.update(cx, |prompt, cx| {
                prompt.set_value(recalled.clone(), window, cx);
                prompt.set_selected_range(end..end, cx);
            });
            draft::text(&self.thread, recalled, cx);
            self.notice = None;
            self.sync_placeholder(window, cx);
            cx.notify();
            true
        }
        pub(super) fn take_submission(
            &mut self,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) -> Option<(String, Vec<Attachment>)> {
            if self.handoff.is_some() {
                self.submit_handoff(window, cx);
                return None;
            }
            self.composition(cx)
        }
        pub(super) fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            let Some((text, attachments)) = self.take_submission(window, cx) else {
                return;
            };
            if !self.turn_open(cx) {
                self.flush_queued_mode(cx);
            }
            let op = Op::Thread(ThreadOp::Input {
                id: self.thread.clone(),
                terminal: None,
                text,
                attachments,
            });
            self.run(op, window, cx, |this, result, window, cx| match result {
                Ok(_) => this.clear_composer(window, cx),
                Err(error) => this.notice = Some(ComposerNote::failed(format!("{error}"))),
            });
        }
        pub(super) fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            let op = Op::Thread(ThreadOp::Cancel {
                id: self.thread.clone(),
            });
            self.run(op, window, cx, |this, result, _window, _cx| {
                if let Err(error) = result {
                    this.notice = Some(ComposerNote::failed(format!("{error}")));
                }
            });
        }
        pub(super) fn start_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            let op = Op::Thread(ThreadOp::StartAgain {
                id: self.thread.clone(),
            });
            self.run(op, window, cx, |this, result, _window, _cx| {
                if let Err(error) = result {
                    this.notice = Some(ComposerNote::failed(format!(
                        "Could not start the thread again: {error}"
                    )));
                }
            });
        }
        pub(super) fn cancel_turn(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            if self.pending_mode_switch.is_some() {
                self.cancel_pending_mode(window, cx);
                return;
            }
            if !self.answering(cx) {
                cx.propagate();
                return;
            }
            self.cancel(window, cx);
        }
    }
    impl Kagan {
        pub(in crate::kagan) fn said_copied(&mut self, cx: &mut Context<Self>) {
            if !self.toasts.holds_undo() {
                self.show_toast(Toast::said("Copied".to_owned()), cx);
            }
        }
    }
}
mod attach {
    use crate::design::popover::PopoverTrigger;
    use crate::design::{
        self, SpaceStep, control_height, fixed, geometry::composer as geo, note::ComposerNote,
        radius, space,
    };
    use crate::kagan::actions::CHAT_MENU;
    use crate::kagan::chat::chip::interactive_chip;
    use crate::kagan::chat::composer::state::Shown;
    use crate::kagan::chat::part::model::Staged;
    use crate::kagan::chat::view::{ActivePopover, ChatView, ComposerMenu, PickComposerRow};
    use crate::kagan::controls::reported;
    use crate::kagan::main_window;
    use crate::theme::{TypeScale as _, row_height};
    use crate::ui_observe::UiObserveExt as _;
    use crate::ui_registry::Facts;
    use gpui::prelude::FluentBuilder as _;
    use gpui::{
        Anchor, AnyElement, App, AppContext as _, ClipboardEntry, Context, ElementId,
        ExternalPaths, FocusHandle, Focusable as _, Image, ImageFormat, ImageSource,
        InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, PathPromptOptions,
        Role, StatefulInteractiveElement as _, Styled as _, StyledImage as _, WeakEntity, Window,
        div, img, px, relative,
    };
    use kg_domain::{ATTACHMENT_LIMIT, ATTACHMENT_MAX_BYTES, Attachment};
    use kg_kit::component::ActiveTheme as _;
    use kg_kit::component::popover::Popover;
    use kg_kit::component::tooltip::Tooltip;
    use kg_kit::component::{Icon, Sizable as _, h_flex, v_flex};
    use kg_kit::icons::IconName;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    pub(super) fn plus(
        view: &mut ChatView,
        shown: &Shown,
        window: &mut Window,
        cx: &mut Context<ChatView>,
    ) -> Option<AnyElement> {
        if shown.archived {
            return None;
        }
        let focus = crate::design::tab_stop(window, cx, "chat-attach-focus");
        let item_focus = crate::design::tab_stop(window, cx, "chat-attach-files-focus");
        let open = matches!(
            view.popover,
            Some(ActivePopover::Composer(ComposerMenu::Attach))
        );
        let weak = cx.weak_entity();
        let opened = weak.clone();
        let closed = weak.clone();
        let escaped = weak.clone();
        let escape_focus = focus.clone();
        let content_item = item_focus.clone();
        let content_chip = focus.clone();
        let button = design::IconButton::new("chat-attach-button", IconName::Plus, "Add files")
            .tooltip("Add files")
            .focus(&focus);
        Some(
            reported(
                "chat-attach",
                Facts {
                    focus: Some(focus),
                    ..Facts::button("Add files")
                },
                div()
                    .capture_key_down(move |event: &KeyDownEvent, window, cx| {
                        if open && event.keystroke.key == "escape" {
                            _ = escaped.update(cx, ChatView::close_composer_menu);
                            window.focus(&escape_focus, cx);
                            cx.stop_propagation();
                        }
                    })
                    .child(
                        Popover::new("chat-attach-popover")
                            .anchor(Anchor::BottomLeft)
                            .appearance(false)
                            .open(open)
                            .on_open_change(move |open, window, cx| {
                                if *open {
                                    _ = opened.update(cx, |this, cx| {
                                        this.open_composer_menu(ComposerMenu::Attach, cx);
                                    });
                                    window.focus(&item_focus, cx);
                                } else {
                                    _ = closed.update(cx, ChatView::close_composer_menu);
                                }
                            })
                            .trigger(PopoverTrigger(button))
                            .content(move |_, _window, cx| {
                                weak.update(cx, |_, cx| {
                                    attach_menu(&weak, &content_item, &content_chip, cx)
                                })
                                .unwrap_or_else(|_| div().into_any_element())
                            }),
                    ),
            )
            .into_any_element(),
        )
    }
    fn pick_attachments(weak: &WeakEntity<ChatView>, window: &mut Window, cx: &mut App) {
        _ = weak.update(cx, |this, cx| {
            this.close_composer_menu(cx);
            this.pick_attachments(window, cx);
        });
    }
    fn attach_menu(
        weak: &WeakEntity<ChatView>,
        row: &FocusHandle,
        chip: &FocusHandle,
        cx: &mut Context<ChatView>,
    ) -> AnyElement {
        let keys = weak.clone();
        let keys_chip = chip.clone();
        let action_weak = weak.clone();
        let picked = weak.clone();
        let focus = row.clone();
        let muted = cx.theme().muted_foreground;
        let item = interactive_chip("chat-attach-files-button", &focus, cx)
            .w_full()
            .h(px(design::ROW_TWO_LINE))
            .px(px(space(SpaceStep::Sm, cx)))
            .gap(px(space(SpaceStep::Sm, cx)))
            .rounded(px(radius(cx)))
            .hover(|row| row.bg(cx.theme().list_hover))
            .on_click(move |_, window, cx| pick_attachments(&picked, window, cx))
            .child(Icon::new(IconName::Paperclip).xsmall())
            .child(
                v_flex()
                    .min_w_0()
                    .flex_1()
                    .line_height(relative(1.2))
                    .child(
                        div()
                            .id("chat-attach-files-name")
                            .ui_container()
                            .child("Attach files"),
                    )
                    .child(
                        div()
                            .id("chat-attach-files-note")
                            .ui_container()
                            .type_caption(cx)
                            .text_color(muted)
                            .child(format!(
                                "Up to {ATTACHMENT_LIMIT} files, {} MB each",
                                ATTACHMENT_MAX_BYTES >> 20
                            )),
                    ),
            );
        design::popover::card(
            "chat-attach-menu",
            design::popover::Width::At(design::popover::NARROW),
            cx,
        )
        .key_context(CHAT_MENU)
        .on_action(move |_: &PickComposerRow, window, cx| {
            cx.stop_propagation();
            pick_attachments(&action_weak, window, cx);
        })
        .capture_key_down(move |event: &KeyDownEvent, window, cx| {
            if matches!(event.keystroke.key.as_str(), "tab" | "escape") {
                _ = keys.update(cx, ChatView::close_composer_menu);
                window.focus(&keys_chip, cx);
                cx.stop_propagation();
            }
        })
        .child(reported(
            "chat-attach-files",
            Facts {
                role: Role::MenuItem,
                focus: Some(focus),
                ..Facts::button("Attach files")
            },
            item,
        ))
        .ui_container()
        .into_any_element()
    }
    pub(super) fn row(
        view: &mut ChatView,
        window: &mut Window,
        cx: &mut Context<ChatView>,
    ) -> Option<AnyElement> {
        if view.attachments.is_empty() {
            return None;
        }
        let mut list = h_flex()
            .id("chat-attachments")
            .ui_container()
            .w_full()
            .flex_wrap()
            .gap(px(space(SpaceStep::Sm, cx)))
            .pb(px(space(SpaceStep::Sm, cx)));
        for (index, staged) in view.attachments.iter().enumerate() {
            list = list.child(staged_card(staged, Some(index), window, cx));
        }
        Some(list.into_any_element())
    }
    fn staged_card(
        staged: &Staged,
        remove: Option<usize>,
        window: &mut Window,
        cx: &mut Context<ChatView>,
    ) -> AnyElement {
        let id = remove.map_or_else(
            || format!("chat-attachment-{}", staged.name()),
            |index| format!("chat-attach-item-{index}"),
        );
        let name = staged.name();
        let size = kg_core::human_size(staged.size);
        let facts = Facts::label(name.clone(), format!("{name}, {size}"));
        let card = card_body(
            staged,
            &name,
            &id,
            &format!("{name} · {size}"),
            None,
            facts,
            cx,
        );
        let Some(index) = remove else {
            return card.into_any_element();
        };
        let remove_id = format!("chat-attach-remove-{index}");
        let focus = crate::design::tab_stop(window, cx, format!("{remove_id}-focus"));
        let tip = format!("Remove {name}");
        let (mark, inset) = if staged.video() {
            let mark = interactive_chip(
                ElementId::Name(format!("{remove_id}-button").into()),
                &focus,
                cx,
            )
            .size(px(fixed::PILL))
            .justify_center()
            .rounded_full()
            .hover(|button| button.bg(cx.theme().list_hover))
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            .on_click(cx.listener(move |this, _, _, cx| this.remove_attachment(index, cx)))
            .child(Icon::new(IconName::X).xsmall())
            .into_any_element();
            (mark, -space(SpaceStep::Xs, cx))
        } else {
            let mark = design::IconButton::new(
                format!("{remove_id}-button"),
                IconName::X,
                format!("Remove {name}"),
            )
            .tooltip(tip)
            .focus(&focus)
            .on_click(cx.listener(move |this, _, _, cx| this.remove_attachment(index, cx)))
            .into_any_element();
            (mark, space(SpaceStep::Xs, cx))
        };
        let chip = div()
            .absolute()
            .top(px(inset))
            .right(px(inset))
            .rounded_full()
            .bg(cx.theme().background)
            .child(reported(
                remove_id,
                Facts {
                    focus: Some(focus),
                    ..Facts::button(format!("Remove {name}"))
                },
                mark,
            ));
        if staged.video() {
            return div().relative().child(card).child(chip).into_any_element();
        }
        card.child(chip).into_any_element()
    }
    fn preview_file(path: String, window: &mut Window, cx: &mut App) {
        let Some((_, kagan)) = main_window::front(cx) else {
            return;
        };
        kagan.update(cx, |kagan, cx| {
            kagan.show_preview(None, path, window, cx);
        });
    }
    fn tile_height(cx: &App) -> f32 {
        row_height(cx) * 2.
    }
    fn tile_width(cx: &App) -> f32 {
        tile_height(cx) + space(SpaceStep::Lg, cx)
    }
    fn file_height(cx: &App) -> f32 {
        control_height(cx) + space(SpaceStep::Lg, cx)
    }
    type Card = crate::ui_registry::Observed<gpui::Stateful<gpui::Div>>;
    fn card_body(
        staged: &Staged,
        name: &str,
        id: &str,
        tip: &str,
        open: Option<String>,
        facts: Facts,
        cx: &App,
    ) -> Card {
        let size = kg_core::human_size(staged.size);
        if let Some(image) = &staged.image {
            return image_card(image, id, tip, open, facts, cx);
        }
        if staged.video() {
            return video_card(name, &size, id, tip, open, facts, cx);
        }
        file_card(name, &size, id, tip, open, facts, cx)
    }
    fn tile(id: &str, cx: &App) -> gpui::Stateful<gpui::Div> {
        div()
            .id(ElementId::Name(id.into()))
            .relative()
            .w(px(tile_width(cx)))
            .h(px(tile_height(cx)))
            .rounded(cx.theme().radius)
            .overflow_hidden()
            .border_1()
            .border_color(cx.theme().border)
    }
    fn with_preview(
        card: gpui::Stateful<gpui::Div>,
        tip: String,
        open: Option<String>,
        facts: Facts,
    ) -> Card {
        card.when_some(open, |card, path| {
            card.cursor_pointer()
                .on_click(move |_, window, cx| preview_file(path.clone(), window, cx))
        })
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        .ui_observe_as(facts)
    }
    fn image_card(
        image: &ImageSource,
        id: &str,
        tip: &str,
        open: Option<String>,
        facts: Facts,
        cx: &App,
    ) -> Card {
        with_preview(tile(id, cx), tip.to_owned(), open, facts).child(
            img(image.clone())
                .size_full()
                .object_fit(gpui::ObjectFit::Cover),
        )
    }
    fn video_card(
        name: &str,
        size: &str,
        id: &str,
        tip: &str,
        open: Option<String>,
        facts: Facts,
        cx: &App,
    ) -> Card {
        with_preview(
            tile(id, cx).bg(cx.theme().secondary),
            tip.to_owned(),
            open,
            facts,
        )
        .child(
            v_flex()
                .size_full()
                .child(
                    v_flex()
                        .flex_1()
                        .min_h_0()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .id(ElementId::Name(format!("{id}-play").into()))
                                .ui_container()
                                .child(
                                    Icon::new(IconName::Play)
                                        .small()
                                        .text_color(cx.theme().muted_foreground),
                                ),
                        ),
                )
                .child(
                    div()
                        .id(ElementId::Name(format!("{id}-name").into()))
                        .ui_container()
                        .w_full()
                        .px(px(space(SpaceStep::Xs, cx)))
                        .bg(cx.theme().background)
                        .line_height(relative(1.2))
                        .child(
                            div()
                                .min_w_0()
                                .type_caption(cx)
                                .text_color(cx.theme().foreground)
                                .text_ellipsis()
                                .child(name.to_owned()),
                        )
                        .child(
                            div()
                                .type_caption(cx)
                                .text_color(cx.theme().muted_foreground)
                                .child(size.to_owned()),
                        ),
                ),
        )
    }
    fn file_card(
        name: &str,
        size: &str,
        id: &str,
        tip: &str,
        open: Option<String>,
        facts: Facts,
        cx: &App,
    ) -> Card {
        let card = h_flex()
            .id(ElementId::Name(id.into()))
            .relative()
            .h(px(file_height(cx)))
            .min_w(px(geo::FILE_CARD_MIN))
            .max_w(px(geo::FILE_CARD_MAX))
            .gap(px(space(SpaceStep::Sm, cx)))
            .px(px(space(SpaceStep::Sm, cx)))
            .pr(px(control_height(cx) + space(SpaceStep::Xs, cx)))
            .items_center()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().secondary);
        with_preview(card, tip.to_owned(), open, facts)
            .child(
                Icon::new(IconName::File)
                    .small()
                    .text_color(cx.theme().muted_foreground),
            )
            .child(
                v_flex()
                    .id(ElementId::Name(format!("{id}-name").into()))
                    .ui_container()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .min_w_0()
                            .text_ellipsis()
                            .type_caption(cx)
                            .child(name.to_owned()),
                    )
                    .child(
                        div()
                            .type_caption(cx)
                            .text_color(cx.theme().muted_foreground)
                            .child(size.to_owned()),
                    ),
            )
    }
    pub(super) fn sent(attachments: &[&Staged], cx: &mut App) -> Option<AnyElement> {
        if attachments.is_empty() {
            return None;
        }
        let total = attachments.len();
        let mut list = h_flex().flex_wrap().gap(px(space(SpaceStep::Sm, cx)));
        for (index, staged) in attachments.iter().enumerate() {
            let name = staged.name();
            let size = kg_core::human_size(staged.size);
            let path = staged.path().map(str::to_owned);
            let id = format!("chat-message-attachment-{index}-{name}");
            let spoken = if total > 1 {
                format!("{name}, {size}, {} of {total}", index + 1)
            } else {
                format!("{name}, {size}")
            };
            let tip = if total > 1 {
                format!("{name} · {size} · {} of {total}", index + 1)
            } else {
                format!("{name} · {size}")
            };
            let facts = Facts {
                hint: path.as_ref().map(|_| "Opens in Preview".into()),
                ..Facts::button(spoken)
            };
            let card = card_body(staged, &name, &id, &tip, path, facts, cx);
            list = list.child(card);
        }
        Some(list.into_any_element())
    }
    impl ChatView {
        pub(super) fn pick_attachments(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            self.notice = None;
            cx.notify();
            let picked = cx.prompt_for_paths(PathPromptOptions {
                files: true,
                directories: false,
                multiple: true,
                prompt: Some("Attach files".into()),
            });
            let handle = window.window_handle();
            cx.spawn(async move |this, cx| {
                let Ok(Ok(Some(paths))) = picked.await else {
                    return;
                };
                _ = cx.update_window(handle, |_, window, cx| {
                    _ = this.update(cx, |this, cx| {
                        this.attach_paths(paths, window, cx);
                    });
                });
            })
            .detach();
        }
        pub(crate) fn attach_paths(
            &mut self,
            paths: Vec<PathBuf>,
            _window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            let remaining = ATTACHMENT_LIMIT.saturating_sub(self.attachments.len());
            if remaining == 0 {
                self.notice = Some(ComposerNote::needs(format!(
                    "A message carries up to {ATTACHMENT_LIMIT} files."
                )));
                cx.notify();
                return;
            }
            self.notice = None;
            cx.notify();
            let read = cx.background_spawn(async move {
                let mut staged = Vec::new();
                let mut refused = None;
                for path in paths {
                    if staged.len() == remaining {
                        refused =
                            Some(format!("A message carries up to {ATTACHMENT_LIMIT} files."));
                        break;
                    }
                    match stage(&path) {
                        Ok(item) => staged.push(item),
                        Err(reason) => refused = Some(reason),
                    }
                }
                (staged, refused)
            });
            cx.spawn(async move |this, cx| {
                let (staged, refused) = read.await;
                _ = this.update(cx, |this, cx| {
                    let mut added = false;
                    let mut refused = refused;
                    for item in staged {
                        if this.attachments.len() >= ATTACHMENT_LIMIT {
                            refused =
                                Some(format!("A message carries up to {ATTACHMENT_LIMIT} files."));
                            break;
                        }
                        this.attachments.push(Staged::new(item));
                        added = true;
                    }
                    this.notice = refused.map(ComposerNote::needs);
                    if added {
                        this.keep_draft(cx);
                    }
                    cx.notify();
                });
            })
            .detach();
        }
        pub(super) fn attach_image(&mut self, image: &Image, cx: &mut Context<Self>) {
            if self.attachments.len() >= ATTACHMENT_LIMIT {
                self.notice = Some(ComposerNote::needs(format!(
                    "A message carries up to {ATTACHMENT_LIMIT} files."
                )));
                cx.notify();
                return;
            }
            let size = image.bytes.len() as u64;
            if size > ATTACHMENT_MAX_BYTES {
                self.notice = Some(ComposerNote::needs(format!(
                    "Pasted image is {}; the limit is {} MB per file.",
                    kg_core::human_size(size),
                    ATTACHMENT_MAX_BYTES >> 20
                )));
                cx.notify();
                return;
            }
            let extension = match image.format {
                ImageFormat::Jpeg => "jpg",
                ImageFormat::Gif => "gif",
                ImageFormat::Webp => "webp",
                ImageFormat::Bmp => "bmp",
                ImageFormat::Svg => "svg",
                ImageFormat::Tiff => "tiff",
                ImageFormat::Ico => "ico",
                ImageFormat::Pnm => "pnm",
                ImageFormat::Png => "png",
            };
            let mime = mime_of(image.format);
            let attachment = Attachment::Image {
                name: format!("Pasted image.{extension}"),
                mime_type: mime.into(),
                data: kg_domain::base64::encode(&image.bytes),
                uri: None,
                size,
            };
            self.attachments
                .push(Staged::with_image(attachment, Arc::new(image.clone())));
            self.notice = None;
            self.keep_draft(cx);
            cx.notify();
        }
        pub(super) fn remove_attachment(&mut self, index: usize, cx: &mut Context<Self>) {
            if index < self.attachments.len() {
                self.attachments.remove(index);
                self.notice = None;
                self.keep_draft(cx);
                cx.notify();
            }
        }
        pub(super) fn paste_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            let Some(clipboard) = cx.read_from_clipboard() else {
                return;
            };
            let (mut paths, mut images, mut strings) = (Vec::new(), Vec::new(), Vec::new());
            for entry in clipboard.entries {
                match entry {
                    ClipboardEntry::ExternalPaths(files) => {
                        paths.extend(files.paths().iter().cloned());
                    }
                    ClipboardEntry::Image(image) => images.push(image),
                    ClipboardEntry::String(text) => strings.push(text),
                }
            }
            if paths.is_empty() && images.is_empty() {
                if let [only] = strings.as_slice() {
                    if let Some(id) = super::refs::parse_thread_ref(&only.text)
                        && super::refs::exists(&id, cx)
                    {
                        self.push_thread_ref(id, cx);
                        window.focus(&self.prompt.read(cx).focus_handle(cx), cx);
                        cx.stop_propagation();
                        return;
                    }
                    let pasted = parse_pasted_paths(&only.text);
                    if !pasted.is_empty() {
                        self.attach_paths(pasted, window, cx);
                        cx.stop_propagation();
                    }
                }
                return;
            }
            for image in &images {
                self.attach_image(image, cx);
            }
            if !paths.is_empty() {
                self.attach_paths(paths, window, cx);
            }
            cx.stop_propagation();
        }
        pub(super) fn attachments(&self) -> Vec<Attachment> {
            self.attachments
                .iter()
                .map(|staged| staged.attachment.clone())
                .collect()
        }
        pub(super) fn clear_attachments(&mut self, cx: &mut Context<Self>) {
            self.attachments.clear();
            self.keep_draft(cx);
        }
        fn keep_draft(&mut self, cx: &mut Context<Self>) {
            let text = self.draft(cx);
            super::draft::keep(&self.thread, text, self.attachments(), cx);
        }
        pub(super) fn take_drop(
            &mut self,
            paths: &ExternalPaths,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            let paths = paths.paths().to_vec();
            if !paths.is_empty() {
                self.attach_paths(paths, window, cx);
            }
        }
    }
    fn stage(path: &Path) -> Result<Attachment, String> {
        let path =
            std::path::absolute(path).map_err(|error| format!("{}: {error}", path.display()))?;
        let metadata = kg_core::local::file_meta(&path)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        if !metadata.is_file() {
            return Err(format!("{} is not a file.", path.display()));
        }
        let name = path
            .file_name()
            .and_then(std::ffi::OsStr::to_str)
            .unwrap_or("file")
            .to_owned();
        if metadata.len() > ATTACHMENT_MAX_BYTES {
            return Err(format!(
                "{name} is {}; the limit is {} MB per file.",
                kg_core::human_size(metadata.len()),
                ATTACHMENT_MAX_BYTES >> 20
            ));
        }
        Ok(match image_kind(&path) {
            Some(format) => Attachment::Image {
                name,
                mime_type: mime_of(format).into(),
                data: String::new(),
                uri: Some(path.display().to_string()),
                size: metadata.len(),
            },
            None => Attachment::File {
                name,
                uri: path.display().to_string(),
                mime_type: Some(mime_of_path(&path).into()),
                size: metadata.len(),
            },
        })
    }
    fn image_kind(path: &Path) -> Option<ImageFormat> {
        Some(match extension(path).as_str() {
            "png" => ImageFormat::Png,
            "jpg" | "jpeg" => ImageFormat::Jpeg,
            "gif" => ImageFormat::Gif,
            "webp" => ImageFormat::Webp,
            "bmp" => ImageFormat::Bmp,
            "svg" => ImageFormat::Svg,
            "tif" | "tiff" => ImageFormat::Tiff,
            "ico" => ImageFormat::Ico,
            "pnm" => ImageFormat::Pnm,
            _ => return None,
        })
    }
    fn mime_of(format: ImageFormat) -> &'static str {
        match format {
            ImageFormat::Png => "image/png",
            ImageFormat::Jpeg => "image/jpeg",
            ImageFormat::Gif => "image/gif",
            ImageFormat::Webp => "image/webp",
            ImageFormat::Bmp => "image/bmp",
            ImageFormat::Svg => "image/svg+xml",
            ImageFormat::Tiff => "image/tiff",
            ImageFormat::Ico => "image/x-icon",
            ImageFormat::Pnm => "image/x-portable-anymap",
        }
    }
    fn mime_of_path(path: &Path) -> &'static str {
        match extension(path).as_str() {
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "gif" => "image/gif",
            "webp" => "image/webp",
            "mp4" | "m4v" => "video/mp4",
            "mov" => "video/quicktime",
            "webm" => "video/webm",
            "pdf" => "application/pdf",
            "json" => "application/json",
            "md" | "markdown" => "text/markdown",
            "csv" => "text/csv",
            "tsv" => "text/tab-separated-values",
            "html" | "htm" => "text/html",
            "txt" | "log" | "rs" | "toml" | "yaml" | "yml" | "js" | "ts" | "tsx" | "jsx" | "py"
            | "go" | "sh" | "zsh" | "bash" | "c" | "h" | "cpp" | "hpp" | "java" | "rb" | "php"
            | "css" | "scss" | "sql" | "xml" => "text/plain",
            _ => "application/octet-stream",
        }
    }
    fn extension(path: &Path) -> String {
        path.extension()
            .and_then(std::ffi::OsStr::to_str)
            .unwrap_or_default()
            .to_ascii_lowercase()
    }
    fn parse_pasted_paths(text: &str) -> Vec<PathBuf> {
        let mut paths = Vec::new();
        for raw in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
            let Some(path) = parse_one_pasted_path(raw) else {
                return Vec::new();
            };
            paths.push(path);
        }
        paths
    }
    fn parse_one_pasted_path(raw: &str) -> Option<PathBuf> {
        if raw.starts_with("file://") {
            let path = url::Url::parse(raw).ok()?.to_file_path().ok()?;
            return path.is_file().then_some(path);
        }
        let unquoted = raw
            .strip_prefix('\'')
            .and_then(|s| s.strip_suffix('\''))
            .or_else(|| raw.strip_prefix('"').and_then(|s| s.strip_suffix('"')))
            .unwrap_or(raw);
        let candidate = PathBuf::from(unquoted);
        if candidate.is_absolute() && candidate.is_file() {
            return Some(candidate);
        }
        #[cfg(unix)]
        if unquoted.contains('\\') {
            let unescaped = unescape_posix_path(unquoted);
            let candidate = PathBuf::from(unescaped);
            if candidate.is_absolute() && candidate.is_file() {
                return Some(candidate);
            }
        }
        None
    }
    #[cfg(unix)]
    fn unescape_posix_path(raw: &str) -> String {
        let mut out = String::with_capacity(raw.len());
        let mut chars = raw.chars();
        while let Some(ch) = chars.next() {
            if ch == '\\'
                && let Some(next) = chars.next()
            {
                out.push(next);
                continue;
            }
            out.push(ch);
        }
        out
    }
    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn a_relative_path_is_staged_as_the_file_the_box_read() {
            let cwd = std::env::current_dir().unwrap();
            let folder = tempfile::Builder::new()
                .prefix("attach-stage-")
                .tempdir_in(&cwd)
                .unwrap();
            let file = folder.path().join("relcheck.txt");
            kg_core::local::write_file(&file, b"worktree\n").unwrap();
            let relative = file.strip_prefix(&cwd).unwrap();
            let attachment = stage(relative).unwrap();
            let Attachment::File { uri, .. } = attachment else {
                panic!("a text file is a file attachment");
            };
            assert_eq!(Path::new(&uri), std::path::absolute(&file).unwrap());
        }
        #[test]
        fn an_image_file_is_staged_without_inline_data() {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("shot.png");
            let bytes = b"\x89PNG\r\n\x1a\npixels";
            kg_core::local::write_file(&file, bytes).unwrap();
            let staged = Staged::new(stage(&file).unwrap());
            let Attachment::Image {
                data, uri, size, ..
            } = &staged.attachment
            else {
                panic!("a png file is an image attachment");
            };
            assert!(data.is_empty(), "a staged image carries no base64 payload");
            let absolute = std::path::absolute(&file).unwrap();
            assert_eq!(uri.as_deref(), absolute.to_str());
            assert_eq!(*size, bytes.len() as u64);
            assert_eq!(staged.size, bytes.len() as u64);
            assert!(matches!(
                staged.image,
                Some(ImageSource::Resource(gpui::Resource::Path(_)))
            ));
        }
        #[test]
        fn a_uri_backed_image_is_staged_without_reading_the_file() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("missing.png");
            let staged = Staged::new(Attachment::Image {
                name: "shot.png".into(),
                mime_type: "image/png".into(),
                data: String::new(),
                uri: Some(path.display().to_string()),
                size: 42,
            });
            assert_eq!(staged.size, 42);
            let Some(ImageSource::Resource(gpui::Resource::Path(resource))) = &staged.image else {
                panic!("a URI-backed image loads from its path");
            };
            assert_eq!(resource.as_ref(), path.as_path());
        }
        #[test]
        fn pasted_local_file_paths_attach_and_plain_text_stays_text() {
            let dir = tempfile::tempdir().unwrap();
            let spaced = dir.path().join("Screenshot 2026.png");
            let second = dir.path().join("notes.txt");
            kg_core::local::write_file(&spaced, b"png").unwrap();
            kg_core::local::write_file(&second, b"hi").unwrap();
            assert_eq!(
                parse_pasted_paths(&spaced.to_string_lossy()),
                vec![spaced.clone()]
            );
            assert_eq!(
                parse_pasted_paths(&format!("'{}'\n\"{}\"", spaced.display(), second.display())),
                vec![spaced.clone(), second]
            );
            let url = url::Url::from_file_path(&spaced).unwrap();
            assert_eq!(parse_pasted_paths(url.as_str()), vec![spaced.clone()]);
            assert!(parse_pasted_paths("just some prose").is_empty());
            assert!(parse_pasted_paths(&format!("{}\nnot a path", spaced.display())).is_empty());
            assert!(parse_pasted_paths(&dir.path().to_string_lossy()).is_empty());
        }
    }
}
mod body {
    use crate::design::geometry::chat::BODY_MAX;
    use crate::design::{
        Button as DesignButton, IconButton, SpaceStep, control_height, fixed, space,
        terminal_ground,
    };
    use crate::kagan::chat::part::model::ToolRow;
    use crate::kagan::chat::view::{ChatRequest, ChatView};
    use crate::kagan::chat::{ids, kind};
    use crate::kagan::controls::control;
    use crate::theme::{
        Tone, TypeScale as _, added, quiet_ink, terminal_color, terminal_selection, type_mono,
    };
    use crate::ui_observe::UiObserveExt as _;
    use crate::ui_registry::Facts;
    use gpui::prelude::FluentBuilder as _;
    use gpui::{
        AnyElement, App, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
        StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, div, px,
    };
    use kg_domain::WorkKind;
    use kg_domain::{PlanEntry, PlanStatus};
    use kg_kit::base::SelectableText;
    use kg_kit::component::ActiveTheme as _;
    use kg_kit::component::scroll::ScrollableElement as _;
    use kg_kit::component::{Icon, Sizable as _, h_flex};
    pub(super) use kg_ui_shared::chat::part::OUTPUT_LINES;
    const ARG_LINES: usize = 3;
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum CopyChip {
        Overlay,
        Header,
    }
    pub(super) fn work_body(
        row: u64,
        tool: &ToolRow,
        kind: &WorkKind,
        folder: Option<&std::path::Path>,
        weak: &WeakEntity<ChatView>,
        window: &mut Window,
        cx: &mut App,
    ) -> impl IntoElement {
        let more = weak
            .read_with(cx, |this, _| this.more.contains(&row))
            .unwrap_or(false);
        let think = tool.call.output.as_deref().unwrap_or_default();
        let output = match kind {
            WorkKind::Execute => terminal_out(row, tool.call.output.as_deref(), tool.running(), cx),
            WorkKind::Edit | WorkKind::Delete | WorkKind::Move => {
                diff_out(row, tool, tool.call.output.as_deref(), folder, cx)
            }
            WorkKind::Think => thought_text(row, think, weak, cx),
            WorkKind::Mcp { .. } => mcp_out(row, tool, cx),
            _ => plain_out(row, tool.call.output.as_deref(), cx),
        };
        let link = match kind {
            WorkKind::Edit | WorkKind::Delete | WorkKind::Move => {
                review_link(row, tool, weak, window, cx)
            }
            WorkKind::Skill { .. } => Some(skill_link(row, window, cx)),
            _ => None,
        };
        let args = matches!(
            kind,
            WorkKind::Read
                | WorkKind::Search
                | WorkKind::Fetch
                | WorkKind::Mcp { .. }
                | WorkKind::Skill { .. }
                | WorkKind::Think
                | WorkKind::Other
        )
        .then(|| args(tool, more, row, weak, cx))
        .flatten();
        let command = matches!(kind, WorkKind::Execute)
            .then(|| command_out(row, tool, cx))
            .flatten();
        div()
            .id(gpui::ElementId::Name(
                format!("chat-work-body-{row}").into(),
            ))
            .py(px(space(SpaceStep::Xs, cx)))
            .gap(px(space(SpaceStep::Xs, cx)))
            .flex()
            .flex_col()
            .min_w_0()
            .children(command)
            .children(args)
            .children(output)
            .children(link)
            .ui_container()
    }
    fn review_link(
        row: u64,
        tool: &ToolRow,
        weak: &WeakEntity<ChatView>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        if !tool.call.diff.is_empty() && tool.running() {
            return None;
        }
        let path = tool.call.diff.first()?.path.clone();
        let chat = weak.clone();
        Some(link(
            row,
            "review",
            "Open in review",
            window,
            cx,
            move |_, cx| {
                _ = chat.update(cx, |_, cx| cx.emit(ChatRequest::Review(path.clone())));
            },
        ))
    }
    fn skill_link(row: u64, window: &mut Window, cx: &mut App) -> AnyElement {
        link(row, "skill", "Open skill", window, cx, |_, cx| {
            crate::kagan::show_skills(cx).detach();
        })
    }
    fn link(
        row: u64,
        name: &'static str,
        label: &'static str,
        window: &mut Window,
        cx: &mut App,
        action: impl Fn(&mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let id = format!("chat-link-{name}-{row}");
        let focus = crate::design::tab_stop(window, cx, id.clone());
        let muted = cx.theme().muted_foreground;
        div()
            .id(gpui::ElementId::Name(id.into()))
            .flex()
            .self_start()
            .items_center()
            .gap(px(space(SpaceStep::Xs, cx)))
            .h(px(crate::theme::control_height(cx)))
            .px(px(space(SpaceStep::Sm, cx)))
            .rounded(px(crate::theme::radius(cx)))
            .track_focus(&focus)
            .tab_stop(true)
            .hover(|link| link.bg(cx.theme().list_hover))
            .focus_visible(|link| link.border_1().border_color(cx.theme().ring))
            .type_body(cx)
            .text_color(cx.theme().foreground)
            .child(label)
            .child(
                Icon::new(kg_kit::icons::IconName::ChevronRight)
                    .xsmall()
                    .text_color(muted),
            )
            .on_click(move |_, window, cx| action(window, cx))
            .ui_observe_as(Facts {
                focus: Some(focus),
                ..Facts::button(label)
            })
            .into_any_element()
    }
    fn mcp_out(row: u64, tool: &ToolRow, cx: &mut App) -> Option<AnyElement> {
        let output = tool.call.output.as_deref()?;
        let count = tool.mcp_items.map(|items| {
            let id = format!("chat-items-{row}");
            div()
                .id(gpui::ElementId::Name(id.into()))
                .ui_observe_as(Facts::button(format!(
                    "{items} {}",
                    if items == 1 { "item" } else { "items" }
                )))
                .type_caption(cx)
                .text_color(cx.theme().muted_foreground)
                .child(format!(
                    "{items} {}",
                    if items == 1 { "item" } else { "items" }
                ))
                .into_any_element()
        });
        let text = plain_out(row, Some(output), cx);
        match (count, text) {
            (None, None) => None,
            (count, text) => Some(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(space(SpaceStep::Xs, cx)))
                    .children(count)
                    .children(text)
                    .into_any_element(),
            ),
        }
    }
    pub(super) fn thought_body(
        row: u64,
        text: &str,
        chat: &WeakEntity<ChatView>,
        cx: &mut App,
    ) -> impl IntoElement {
        div()
            .id(gpui::ElementId::Name(
                format!("chat-thought-body-{row}").into(),
            ))
            .ui_container()
            .child(
                div()
                    .max_h(px(BODY_MAX))
                    .overflow_y_scrollbar()
                    .id(gpui::ElementId::Name(
                        format!("chat-thought-{row}-scroll").into(),
                    ))
                    .type_body(cx)
                    .line_height(gpui::relative(crate::design::prose::LINE_HEIGHT))
                    .text_color(quiet_ink(cx))
                    .child({
                        let view = crate::design::prose::view(
                            format!("chat-thought-md-{row}"),
                            text.to_owned(),
                            ids::order(row, 0, 0),
                            crate::design::prose::Blocks::Box,
                            cx,
                        );
                        #[cfg(feature = "desktop")]
                        {
                            crate::kagan::browser::links::chat_links(view, chat)
                        }
                        #[cfg(not(feature = "desktop"))]
                        {
                            let _ = chat;
                            view
                        }
                    }),
            )
    }
    pub(super) fn plan_body(row: u64, entries: &[PlanEntry], cx: &mut App) -> impl IntoElement {
        let mut steps: Vec<AnyElement> = Vec::new();
        for (index, entry) in entries.iter().enumerate() {
            let (icon, color, word) = match entry.status {
                PlanStatus::Completed => (
                    kg_kit::icons::IconName::CircleCheck,
                    Tone::Done.color(cx),
                    "done",
                ),
                PlanStatus::InProgress => (
                    kg_kit::icons::IconName::CircleDot,
                    Tone::Busy.color(cx),
                    "in progress",
                ),
                PlanStatus::Pending => (
                    kg_kit::icons::IconName::Circle,
                    cx.theme().muted_foreground,
                    "pending",
                ),
            };
            let mut text = div()
                .type_caption(cx)
                .text_color(cx.theme().foreground)
                .child(entry.text.clone());
            if entry.status == PlanStatus::Completed {
                text = text.line_through().text_color(cx.theme().muted_foreground);
            }
            steps.push(
                div()
                    .id(gpui::ElementId::Name(
                        format!("chat-plan-{row}-{index}").into(),
                    ))
                    .h(px(control_height(cx)))
                    .flex()
                    .items_center()
                    .gap(px(space(SpaceStep::Sm, cx)))
                    .child(Icon::new(icon).xsmall().text_color(color))
                    .child(text)
                    .child(
                        div()
                            .ml_auto()
                            .type_caption(cx)
                            .text_color(cx.theme().muted_foreground)
                            .child(word),
                    )
                    .into_any_element(),
            );
        }
        div()
            .id(gpui::ElementId::Name(
                format!("chat-plan-body-{row}").into(),
            ))
            .py(px(space(SpaceStep::Xs, cx)))
            .children(steps)
            .ui_container()
    }
    fn args(
        tool: &ToolRow,
        more: bool,
        row: u64,
        weak: &WeakEntity<ChatView>,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let entries: Vec<(String, String)> = match tool.call.input.as_ref()? {
            serde_json::Value::Object(map) => map
                .iter()
                .map(|(key, value)| (key.clone(), value_text(value)))
                .collect(),
            other => vec![("input".into(), value_text(other))],
        };
        if entries.is_empty() {
            return None;
        }
        let hidden = entries.len().saturating_sub(ARG_LINES);
        let shown = if more {
            entries.len()
        } else {
            ARG_LINES.min(entries.len())
        };
        let mono = cx.theme().mono_font_family.clone();
        let lines: Vec<AnyElement> = entries
            .iter()
            .take(shown)
            .map(|(key, value)| {
                h_flex()
                    .gap(px(space(SpaceStep::Xs, cx)))
                    .type_caption(cx)
                    .font_family(mono.clone())
                    .child(
                        div()
                            .flex_none()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!("{key}:")),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .text_color(cx.theme().foreground)
                            .child(value.clone()),
                    )
                    .into_any_element()
            })
            .collect();
        let button = (hidden > 0).then(|| {
            let label = if more {
                "Show less".to_owned()
            } else {
                format!("Show {hidden} more")
            };
            let id = format!("chat-more-{row}");
            let weak = weak.clone();
            let click = move |cx: &mut App| {
                _ = weak.update(cx, |this, cx| this.toggle_more(row, cx));
            };
            DesignButton::quiet(id, label)
                .on_click(move |_, _, cx| click(cx))
                .into_any_element()
        });
        Some(
            div()
                .id(gpui::ElementId::Name(format!("chat-args-{row}").into()))
                .py(px(space(SpaceStep::Xs, cx)))
                .flex()
                .flex_col()
                .children(lines)
                .children(button)
                .into_any_element(),
        )
    }
    fn value_text(value: &serde_json::Value) -> String {
        match value {
            serde_json::Value::String(text) => text.clone(),
            other => other.to_string(),
        }
    }
    fn output_fact(text: &str, word: &'static str) -> Facts {
        Facts {
            role: gpui::Role::Label,
            value: Some(text.to_owned().into()),
            ..Facts::button(word)
        }
    }
    type Line = (String, Option<Hsla>);
    #[derive(Clone, Copy)]
    struct Block<'a> {
        name: &'a str,
        word: &'static str,
        row: u64,
        place: u32,
        more: bool,
        terminal: bool,
        copy: CopyChip,
    }
    fn output_block(block: Block<'_>, lines: Vec<Line>, text: String, cx: &mut App) -> AnyElement {
        let Block {
            name,
            word,
            row,
            place,
            more,
            terminal,
            copy,
        } = block;
        let id = gpui::ElementId::Name(name.to_owned().into());
        let block = div()
            .max_h(px(BODY_MAX))
            .overflow_y_scrollbar()
            .id(gpui::ElementId::Name(format!("{name}-scroll").into()))
            .px(px(space(SpaceStep::Sm, cx)))
            .py(px(space(SpaceStep::Xs, cx)))
            .whitespace_nowrap()
            .rounded(cx.theme().radius)
            .font_family(cx.theme().mono_font_family.clone())
            .text_size(px(type_mono(cx)));
        let block = if terminal {
            let ground = terminal_color(kg_domain::GridColor::Background, cx);
            block
                .bg(ground)
                .text_color(terminal_color(kg_domain::GridColor::Foreground, cx))
                .when(ground == terminal_ground(cx), |block| {
                    block.border_1().border_color(cx.theme().border)
                })
        } else {
            block
                .border_1()
                .border_color(cx.theme().border)
                .bg(cx.theme().secondary)
        }
        .children(lines.into_iter().enumerate().map(|(index, (line, color))| {
            let id = gpui::ElementId::Name(format!("{name}-line-{index}").into());
            let run = SelectableText::new(id, line).document_order(ids::order(
                row,
                place,
                u32::try_from(index).unwrap_or(u32::MAX),
            ));
            let run = if terminal {
                run.selection_color(terminal_selection(cx))
            } else {
                run
            };
            match color {
                Some(color) => run
                    .text_style(gpui::TextStyleRefinement {
                        color: Some(color),
                        ..Default::default()
                    })
                    .into_any_element(),
                None => run.into_any_element(),
            }
        }))
        .children(more.then(|| {
            div()
                .type_caption(cx)
                .text_color(cx.theme().muted_foreground)
                .child("… (truncated)")
                .into_any_element()
        }))
        .into_any_element();
        div()
            .id(id)
            .group("chat-block")
            .relative()
            .ui_observe_as(output_fact(&text, word))
            .child(block)
            .when(copy == CopyChip::Overlay, |block| {
                block.child(copy_block(name, text, word, cx))
            })
            .into_any_element()
    }
    fn copy_block(name: &str, text: String, word: &'static str, cx: &mut App) -> AnyElement {
        let id = format!("{name}-copy");
        let label = format!("Copy the {}", word.to_lowercase());
        div()
            .id(gpui::ElementId::Name(id.clone().into()))
            .ui_observe_as(Facts::button(label.clone()))
            .absolute()
            .top(px(fixed::GAP_TIGHT))
            .right(px(fixed::GAP_TIGHT))
            .invisible()
            .group_hover("chat-block", gpui::Styled::visible)
            .rounded(cx.theme().radius)
            .bg(cx.theme().secondary)
            .child(
                IconButton::new(format!("{id}-button"), kg_kit::icons::IconName::Copy, label)
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.clone()));
                    }),
            )
            .into_any_element()
    }
    fn command_out(row: u64, tool: &ToolRow, cx: &mut App) -> Option<AnyElement> {
        let command = kind::command(&tool.call)?;
        let lines: Vec<Line> = command
            .lines()
            .map(|line| (line.to_owned(), None))
            .collect();
        Some(output_block(
            Block {
                name: &format!("chat-command-{row}"),
                word: "Command",
                row,
                place: 0,
                more: false,
                terminal: false,
                copy: CopyChip::Overlay,
            },
            lines,
            command.to_owned(),
            cx,
        ))
    }
    fn plain_out(row: u64, output: Option<&str>, cx: &mut App) -> Option<AnyElement> {
        let output = output?;
        let lines: Vec<Line> = kind::unfenced(output)
            .lines()
            .take(OUTPUT_LINES)
            .map(|line| (line.to_owned(), None))
            .collect();
        let text = lines
            .iter()
            .map(|(line, _)| line.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        Some(output_block(
            Block {
                name: &format!("chat-output-{row}"),
                word: "Output",
                row,
                place: 0,
                more: false,
                terminal: false,
                copy: CopyChip::Overlay,
            },
            lines,
            text,
            cx,
        ))
    }
    fn terminal_out(
        row: u64,
        output: Option<&str>,
        live: bool,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let output = kind::unfenced(output?);
        let mut lines: Vec<&str> = if live {
            output.lines().rev().take(OUTPUT_LINES).collect()
        } else {
            output.lines().take(OUTPUT_LINES).collect()
        };
        if live {
            lines.reverse();
        }
        let text = lines.join("\n");
        Some(output_block(
            Block {
                name: &format!("chat-terminal-{row}"),
                word: "Output",
                row,
                place: 1,
                more: false,
                terminal: true,
                copy: CopyChip::Overlay,
            },
            lines
                .into_iter()
                .map(|line| (line.to_owned(), None))
                .collect(),
            text,
            cx,
        ))
    }
    fn thought_text(
        row: u64,
        text: &str,
        weak: &WeakEntity<ChatView>,
        cx: &mut App,
    ) -> Option<AnyElement> {
        (!text.trim().is_empty()).then(|| thought_body(row, text, weak, cx).into_any_element())
    }
    fn diff_out(
        row: u64,
        tool: &ToolRow,
        output: Option<&str>,
        folder: Option<&std::path::Path>,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let Some(body) = tool.diff_body.as_ref() else {
            return plain_out(row, output, cx);
        };
        let foreground = terminal_color(kg_domain::GridColor::Foreground, cx);
        let blocks = body
            .files
            .iter()
            .enumerate()
            .map(|(index, file)| {
                let lines: Vec<Line> = file
                    .lines
                    .iter()
                    .map(|line| {
                        let color = if line.starts_with("@@") {
                            cx.theme().muted_foreground
                        } else if line.starts_with('+') {
                            added(cx)
                        } else if line.starts_with('-') {
                            Tone::Failed.color(cx)
                        } else {
                            foreground
                        };
                        (line.clone(), Some(color))
                    })
                    .collect();
                div()
                    .id(gpui::ElementId::Name(
                        format!("chat-diff-file-{row}-{index}").into(),
                    ))
                    .flex()
                    .flex_col()
                    .gap(px(space(SpaceStep::Xs, cx)))
                    .child(diff_header(row, index, &file.path, folder, cx))
                    .child(output_block(
                        Block {
                            name: &format!("chat-diff-{row}-{index}"),
                            word: "Diff",
                            row,
                            place: u32::try_from(index).unwrap_or(u32::MAX),
                            more: body.more && index + 1 == body.files.len(),
                            terminal: true,
                            copy: CopyChip::Header,
                        },
                        lines,
                        file.lines.join("\n"),
                        cx,
                    ))
                    .into_any_element()
            })
            .collect::<Vec<_>>();
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(space(SpaceStep::Xs, cx)))
                .children(blocks)
                .into_any_element(),
        )
    }
    fn diff_header(
        row: u64,
        index: usize,
        path: &str,
        folder: Option<&std::path::Path>,
        cx: &App,
    ) -> AnyElement {
        let shown = kind::from_folder(path, folder);
        let (dir, name) = shown
            .rsplit_once(['/', '\\'])
            .map_or(("", shown.as_str()), |(dir, name)| (dir, name));
        let full = path.to_owned();
        h_flex()
            .id(gpui::ElementId::Name(
                format!("chat-diff-head-{row}-{index}").into(),
            ))
            .h(px(crate::theme::row_height(cx)))
            .items_center()
            .px(px(space(SpaceStep::Sm, cx)))
            .child(
                div()
                    .id(gpui::ElementId::Name(
                        format!("chat-diff-folder-{row}-{index}").into(),
                    ))
                    .flex_none()
                    .whitespace_nowrap()
                    .font_family(cx.theme().mono_font_family.clone())
                    .type_caption(cx)
                    .text_color(cx.theme().muted_foreground)
                    .when(!dir.is_empty(), |header| {
                        header.child(format!("{dir}{}", std::path::MAIN_SEPARATOR))
                    })
                    .ui_container(),
            )
            .child(
                div()
                    .id(gpui::ElementId::Name(
                        format!("chat-diff-name-{row}-{index}").into(),
                    ))
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .font_family(cx.theme().mono_font_family.clone())
                    .type_caption(cx)
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(name.to_owned())
                    .ui_container(),
            )
            .child(
                div().ml_auto().flex_none().child(control(
                    format!("chat-diff-copy-{row}-{index}"),
                    Facts::button("Copy path"),
                    IconButton::new(
                        format!("chat-diff-copy-{row}-{index}-button"),
                        kg_kit::icons::IconName::Copy,
                        "Copy path",
                    )
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(full.clone()));
                    }),
                )),
            )
            .ui_observe_as(Facts::label(shown.clone(), path.to_owned()))
            .into_any_element()
    }
}
mod card {
    use crate::design::{SpaceStep, space};
    use crate::kagan::chat::view::ChatView;
    use crate::kagan::chat::{ids, kind};
    use crate::kagan::{ask_form, attention, question};
    use crate::theme::TypeScale as _;
    use crate::ui_observe::UiObserveExt as _;
    use crate::ui_registry::Facts;
    use gpui::prelude::FluentBuilder as _;
    use gpui::{
        AnyElement, App, Context, Focusable as _, InteractiveElement as _, IntoElement,
        ParentElement as _, StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, div,
        px,
    };
    use kg_domain::PendingInteraction;
    use kg_kit::component::ActiveTheme as _;
    use kg_kit::component::tooltip::Tooltip;
    use std::rc::Rc;
    const SCOPE: &str = "Always allow stops this agent asking before this kind of call.";
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(super) enum RunsIn {
        Worktree,
        OwnFolder,
    }
    impl RunsIn {
        fn sentence(self) -> &'static str {
            match self {
                Self::Worktree => "It runs in this thread's worktree.",
                Self::OwnFolder => "It runs in the thread's own folder.",
            }
        }
    }
    impl ChatView {
        pub(super) fn asked(&self, cx: &App) -> Option<(PendingInteraction, usize)> {
            let attention = attention::global(cx);
            let mut waiting = attention
                .read(cx)
                .questions
                .iter()
                .filter(|asked| asked.thread_id == self.thread && asked.is_permission());
            let first = waiting.next()?.clone();
            Some((first, 1 + waiting.count()))
        }
        pub(super) fn question(
            &self,
            cx: &App,
        ) -> Option<(PendingInteraction, ask_form::Draft, bool)> {
            let attention = attention::global(cx);
            let asked = attention
                .read(cx)
                .questions
                .iter()
                .find(|asked| asked.thread_id == self.thread && !asked.is_permission())?
                .clone();
            let asks = ask_form::global(cx);
            let asks = asks.read(cx);
            let draft = asks.drafts.get(&asked.id)?.clone();
            let collapsed = asks.collapsed.contains(&asked.id);
            Some((asked, draft, collapsed))
        }
        pub(super) fn waiting_question(&self, cx: &App) -> bool {
            let attention = attention::global(cx);
            attention
                .read(cx)
                .questions
                .iter()
                .any(|asked| asked.thread_id == self.thread && !asked.is_permission())
        }
        pub(super) fn question_left(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            if self.asked(cx).is_none()
                && !self.waiting_question(cx)
                && std::mem::take(&mut self.asking)
            {
                if self.place != super::Place::Center {
                    return;
                }
                let focus = self.prompt.read(cx).focus_handle(cx);
                cx.defer_in(window, move |_, window, cx| window.focus(&focus, cx));
            }
        }
        pub(super) fn approval_detail(
            &self,
            id: &kg_domain::PendingInteractionId,
            cx: &App,
        ) -> (Option<String>, Option<RunsIn>) {
            let Some(tool) = self.transcript.approval(id) else {
                return (None, None);
            };
            let client = crate::HostClient::global(cx);
            let worktree = client.thread(&self.thread, cx).is_some_and(|thread| {
                thread.environment_id.as_ref().is_some_and(|id| {
                    client.environment(id, cx).is_some_and(|environment| {
                        environment.provider == kg_domain::EnvironmentProvider::Worktree
                    })
                })
            });
            (
                kind::title_of(tool, self.folder(cx).as_deref()),
                runs_in(tool.call.kind, worktree),
            )
        }
    }
    pub(super) fn approval_card(
        asked: &kg_domain::PendingInteraction,
        tool_title: Option<&str>,
        runs_in: Option<RunsIn>,
        weak: &WeakEntity<ChatView>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let always = asked.options.iter().any(|option| option.role.is_none());
        let detail = detail(&asked.id, tool_title, runs_in, always, cx);
        let failed: question::Failed = {
            let weak = weak.clone();
            Rc::new(move |cx, text| {
                _ = weak.update(cx, |this, cx| this.say(text, cx));
            })
        };
        div()
            .id(ids::named("approval", &asked.id.0))
            .child(question::permission_card(
                asked,
                Some(detail),
                &failed,
                window,
                cx,
            ))
            .ui_container()
            .into_any_element()
    }
    pub(super) fn runs_in(kind: Option<kg_domain::ToolKind>, environment: bool) -> Option<RunsIn> {
        matches!(
            kind,
            Some(kg_domain::ToolKind::Execute | kg_domain::ToolKind::Edit)
        )
        .then_some(if environment {
            RunsIn::Worktree
        } else {
            RunsIn::OwnFolder
        })
    }
    fn detail(
        id: &kg_domain::PendingInteractionId,
        tool_title: Option<&str>,
        runs_in: Option<RunsIn>,
        always: bool,
        cx: &mut App,
    ) -> gpui::AnyElement {
        let mono = cx.theme().mono_font_family.clone();
        div()
            .flex()
            .flex_col()
            .gap(px(space(SpaceStep::Xs, cx)))
            .when_some(tool_title.map(str::to_owned), |detail, title| {
                let tip = title.clone();
                let fact = Facts {
                    role: gpui::Role::Label,
                    ..Facts::button(title.clone())
                };
                detail.child(
                    div()
                        .id(gpui::ElementId::Name(
                            format!("chat-approval-value-{}", id.0).into(),
                        ))
                        .ui_observe_as(fact)
                        .px(px(space(SpaceStep::Sm, cx)))
                        .py(px(space(SpaceStep::Xs, cx)))
                        .rounded(cx.theme().radius)
                        .bg(cx.theme().input)
                        .font_family(mono)
                        .type_caption(cx)
                        .text_color(cx.theme().foreground)
                        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                        .child(title),
                )
            })
            .when_some(runs_in, |detail, runs_in| {
                let line = runs_in.sentence();
                detail.child(
                    div()
                        .id(gpui::ElementId::Name(
                            format!("chat-approval-runs-{}", id.0).into(),
                        ))
                        .ui_observe_as(Facts {
                            role: gpui::Role::Label,
                            ..Facts::button(line)
                        })
                        .type_caption(cx)
                        .text_color(cx.theme().muted_foreground)
                        .child(line),
                )
            })
            .when(always, |detail| {
                detail.child(
                    div()
                        .id(gpui::ElementId::Name(
                            format!("chat-approval-scope-{}", id.0).into(),
                        ))
                        .ui_observe_as(Facts {
                            role: gpui::Role::Label,
                            value: Some(SCOPE.into()),
                            ..Facts::button(SCOPE)
                        })
                        .type_caption(cx)
                        .text_color(cx.theme().muted_foreground)
                        .child(SCOPE),
                )
            })
            .into_any_element()
    }
    #[cfg(test)]
    mod tests;
}
mod center {
    use crate::kagan::Kagan;
    use crate::kagan::chat::view::{ChatRequest, ChatView};
    #[cfg(feature = "desktop")]
    use crate::kagan::main_window;
    use crate::kagan::screen::state::{Center, Shown};
    #[cfg(feature = "desktop")]
    use gpui::App;
    use gpui::{Context, Entity, Window};
    impl Kagan {
        pub(crate) fn shown_chat(&self) -> Option<Entity<ChatView>> {
            match self.screen.current() {
                Center::Work(Shown::Chat(view)) => Some(view.clone()),
                _ => None,
            }
        }
        pub(crate) fn heard_chat(
            &mut self,
            chat: &Entity<ChatView>,
            request: &ChatRequest,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            match request {
                ChatRequest::Select(id) => self.select(id.clone(), window, cx),
                ChatRequest::Review(path) => self.open_review(path.clone().into(), window, cx),
                #[cfg(feature = "desktop")]
                ChatRequest::Link { url, event } => self.activate_chat_link(url, event, window, cx),
                ChatRequest::NewThreadHere => {
                    let thread = chat.read(cx).thread().clone();
                    self.new_thread_here(&thread, window, cx);
                }
                ChatRequest::MoveTo(project) => {
                    let thread = chat.read(cx).thread().clone();
                    self.move_thread(&thread, project.clone(), cx);
                }
                ChatRequest::FocusWork => self.focus_work(window, cx),
                ChatRequest::Copied(text) => Self::copied(text.clone(), Some(chat.downgrade()), cx),
                ChatRequest::Note(text) => {
                    self.note = Some(text.clone().into());
                    cx.notify();
                }
            }
        }
    }
    #[cfg(feature = "desktop")]
    pub(crate) fn attach_file(
        path: std::path::PathBuf,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<(), kg_domain::OpError> {
        let Some((handle, kagan)) = main_window::front(cx) else {
            return Err(kg_domain::OpError::NotFound("no window has a chat".into()));
        };
        if handle != window.window_handle() {
            return Err(kg_domain::OpError::NotFound(
                "this window has no chat".into(),
            ));
        }
        let chat = kagan
            .update(cx, |kagan, _| kagan.shown_chat())
            .ok_or_else(|| kg_domain::OpError::NotFound("this screen has no chat".into()))?;
        chat.update(cx, |chat, cx| {
            chat.attach_paths(vec![path], window, cx);
        });
        Ok(())
    }
}
mod chip {
    use gpui::{App, ElementId, FocusHandle, InteractiveElement as _, Stateful, Styled as _};
    use kg_kit::component::{ActiveTheme as _, h_flex};
    pub(super) fn interactive_chip(
        id: impl Into<ElementId>,
        focus: &FocusHandle,
        cx: &App,
    ) -> Stateful<gpui::Div> {
        let ring = cx.theme().ring;
        h_flex()
            .id(id)
            .cursor_pointer()
            .items_center()
            .border_1()
            .border_color(gpui::transparent_black())
            .focus_visible(move |chip| chip.border_color(ring))
            .track_focus(focus)
    }
}
mod composer {
    mod field {
        use super::history;
        use super::words::end_line;
        use crate::design::{self, SpaceStep, alpha, note::ComposerNote, space};
        use crate::kagan::actions::SaveDiagnostics;
        use crate::kagan::chat::composer::state::Shown;
        use crate::kagan::chat::view::{ChatRequest, ChatView};
        use crate::kagan::controls::{control, dispatch, menu_item};
        use crate::kagan::start::state::Reuse;
        use crate::theme::{SpaceScale as _, TypeScale as _};
        use crate::ui_observe::UiObserveExt as _;
        use crate::ui_registry::Facts;
        use gpui::{
            AnyElement, App, Context, Focusable as _, InteractiveElement as _, IntoElement,
            ParentElement as _, Role, Styled as _, Window, div, px,
        };
        use kg_kit::component::ActiveTheme as _;
        use kg_kit::component::input::{Paste, Textarea};
        use kg_kit::component::menu::PopupMenuItem;
        use kg_kit::component::{Sizable as _, h_flex, v_flex};
        use kg_kit::icons::IconName;
        pub(super) fn boxed(
            view: &mut ChatView,
            shown: &Shown,
            hint: &str,
            revealed: bool,
            action: Option<AnyElement>,
            window: &mut Window,
            cx: &mut Context<ChatView>,
        ) -> AnyElement {
            let border = if shown.focused {
                cx.theme().ring
            } else {
                cx.theme().input
            };
            let empty = view.prompt.read(cx).value().trim().is_empty();
            let stopped = (!shown.turn.running() && !empty).then(|| {
                if shown.archived {
                    "This thread is archived.".to_owned()
                } else {
                    end_line(view, cx)
                }
            });
            let note = view
                .notice
                .clone()
                .or_else(|| view.page_problem().map(ComposerNote::failed))
                .or_else(|| stopped.map(ComposerNote::needs))
                .or_else(|| {
                    view.command_hint(&view.prompt.read(cx).value())
                        .map(ComposerNote::hint)
                });
            let refs = crate::kagan::chat::refs::row(&view.thread_refs, window, cx);
            let handoff = crate::kagan::chat::handoff::bar(view, window, cx);
            v_flex()
                .id("chat-box")
                .group("chat-box")
                .ui_container()
                .w_full()
                .p(px(space(SpaceStep::Md, cx)))
                .border_1()
                .border_color(border)
                .rounded(cx.theme().radius)
                .bg(cx.theme().secondary)
                .capture_action(
                    cx.listener(|this, _: &Paste, window, cx| this.paste_files(window, cx)),
                )
                .capture_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                    if event.keystroke.key.eq_ignore_ascii_case("v")
                        && event.keystroke.modifiers.secondary(cx)
                    {
                        this.paste_files(window, cx);
                    }
                }))
                .on_drop(
                    cx.listener(|this, paths: &gpui::ExternalPaths, window, cx| {
                        this.take_drop(paths, window, cx);
                    }),
                )
                .children(handoff)
                .children(refs)
                .child(area(
                    view,
                    shown.archived || (!shown.turn.running() && view.handoff.is_none()),
                    hint,
                    cx,
                ))
                .children(history_strip(view, cx))
                .children(crate::kagan::chat::attach::row(view, window, cx))
                .children(note.map(|note| {
                    let facts = crate::ui_registry::Facts::label(note.tone().word(), note.text());
                    control(
                        "chat-note",
                        facts,
                        crate::design::note::line("chat-note-line", &note, cx),
                    )
                    .into_any_element()
                }))
                .child(toolbar(view, shown, revealed, action, window, cx))
                .into_any_element()
        }
        fn history_strip(view: &ChatView, cx: &App) -> Option<AnyElement> {
            view.history.active()?;
            let entries = history::entries(&view.transcript.rows);
            let text = view.history.caption(&entries)?;
            Some(
                div()
                    .id("chat-history")
                    .ui_observe_as(Facts::label("History", text.clone()))
                    .w_full()
                    .flex()
                    .items_center()
                    .px(px(space(SpaceStep::Sm, cx)))
                    .type_caption(cx)
                    .text_color(cx.theme().muted_foreground)
                    .child(text)
                    .into_any_element(),
            )
        }
        fn area(
            view: &ChatView,
            stopped: bool,
            hint: &str,
            cx: &mut Context<ChatView>,
        ) -> impl IntoElement {
            let value = view.prompt.read(cx).value().to_string();
            div()
                .relative()
                .overflow_hidden()
                .pb(px(space(SpaceStep::Sm, cx)))
                .child(
                    div()
                        .id("chat-prompt")
                        .ui_observe_as(Facts {
                            role: Role::TextInput,
                            name: "Prompt".into(),
                            value: Some(value.into()),
                            disabled: stopped,
                            selected: None,
                            focus: Some(view.prompt.read(cx).focus_handle(cx)),
                            hint: Some(hint.into()),
                        })
                        .child(
                            Textarea::new(&view.prompt)
                                .bordered(false)
                                .appearance(false)
                                .readonly(stopped)
                                .text_size(px(crate::theme::type_body(cx)))
                                .small(),
                        ),
                )
        }
        fn toolbar(
            view: &mut ChatView,
            shown: &Shown,
            revealed: bool,
            action: Option<AnyElement>,
            window: &mut Window,
            cx: &mut Context<ChatView>,
        ) -> AnyElement {
            let menu = if shown.turn.running() || shown.archived {
                None
            } else {
                more(view, window, cx)
            };
            let indicator = !view.transcript.options.is_empty()
                || view.handoff.is_some()
                || matches!(
                    shown.turn,
                    crate::kagan::chat::composer::state::Turn::Answering
                );
            let opacity = if revealed {
                alpha::SHOWN
            } else if indicator {
                alpha::FAINT
            } else {
                0.
            };
            let controls_focus = view.controls_focus.clone();
            h_flex()
                .items_center()
                .gap(px(space(SpaceStep::Sm, cx)))
                .min_w_0()
                .child(
                    div()
                        .id("chat-controls")
                        .track_focus(&controls_focus)
                        .flex()
                        .items_center()
                        .gap_sm(cx)
                        .min_w_0()
                        .opacity(opacity)
                        .group_hover("chat-box", |row| row.opacity(alpha::SHOWN))
                        .children(crate::kagan::chat::attach::plus(view, shown, window, cx))
                        .children(crate::kagan::chat::mode::controls(view, shown, window, cx))
                        .children(crate::kagan::header::prompt(window, cx))
                        .children(menu)
                        .ui_observe_as(Facts {
                            role: Role::Group,
                            value: Some(if revealed { "shown" } else { "hidden" }.into()),
                            ..Facts::button("Composer controls")
                        }),
                )
                .child(div().flex_1())
                .children(action)
                .into_any_element()
        }
        pub(super) fn controls_revealed(
            view: &ChatView,
            window: &mut Window,
            cx: &mut Context<ChatView>,
        ) -> bool {
            if view.popover.is_some() {
                return true;
            }
            view.prompt.read(cx).focus_handle(cx).is_focused(window)
                || view.controls_focus.contains_focused(window, cx)
        }
        fn more(
            view: &ChatView,
            window: &mut Window,
            cx: &mut Context<ChatView>,
        ) -> Option<AnyElement> {
            let reuse = Reuse::of(&view.thread, cx).is_some();
            let recovery = crate::HostClient::global(cx).recovery(&view.thread, cx);
            if !reuse && !recovery {
                return None;
            }
            let focus = crate::design::tab_stop(window, cx, "chat-more-focus");
            let chat = cx.weak_entity();
            Some(
                design::Button::quiet("chat-more", "More")
                    .icon(IconName::Ellipsis)
                    .tooltip("More")
                    .focus(&focus)
                    .menu(move |menu, _, _| {
                        let menu = if reuse {
                            let chat = chat.clone();
                            menu.item(
                                PopupMenuItem::element(|_, _| {
                                    menu_item("chat-new-thread", "New thread here…")
                                })
                                .on_click(move |_, _, cx| {
                                    _ = chat
                                        .update(cx, |_, cx| cx.emit(ChatRequest::NewThreadHere));
                                }),
                            )
                        } else {
                            menu
                        };
                        if recovery {
                            menu.item(
                                PopupMenuItem::element(|_, _| {
                                    menu_item("chat-save-diagnostics", "Save diagnostics")
                                })
                                .on_click(dispatch(SaveDiagnostics)),
                            )
                        } else {
                            menu
                        }
                    })
                    .into_any_element(),
            )
        }
    }
    pub(super) mod history {
        use crate::kagan::chat::part::model::{Row, RowKind};
        use kg_domain::Role;
        use std::{ops::Range, rc::Rc};
        #[derive(Default)]
        pub(in crate::kagan::chat) struct PromptHistory {
            active: Option<usize>,
            saved_draft: Option<String>,
        }
        pub(in crate::kagan::chat) struct Snapshot<'a> {
            pub(in crate::kagan::chat) text: &'a str,
            pub(in crate::kagan::chat) selection: Range<usize>,
            pub(in crate::kagan::chat) entries: &'a [String],
            pub(in crate::kagan::chat) modified: bool,
            pub(in crate::kagan::chat) menu_open: bool,
        }
        pub(in crate::kagan::chat) fn entries(rows: &[Rc<Row>]) -> Vec<String> {
            rows.iter()
                .rev()
                .filter_map(|row| match &row.kind {
                    RowKind::Message {
                        role: Role::User,
                        text,
                        ..
                    } if !text.trim().is_empty() => Some(text.to_string()),
                    _ => None,
                })
                .collect()
        }
        impl PromptHistory {
            pub(in crate::kagan::chat) fn active(&self) -> Option<usize> {
                self.active
            }
            pub(in crate::kagan::chat) fn position(
                &self,
                entries: &[String],
            ) -> Option<(usize, usize)> {
                let index = self.active?;
                (index < entries.len()).then_some((index, entries.len()))
            }
            pub(in crate::kagan::chat) fn caption(&self, entries: &[String]) -> Option<String> {
                let (index, total) = self.position(entries)?;
                Some(format!("History {} / {}", index + 1, total))
            }
            pub(in crate::kagan::chat) fn reset(&mut self) {
                self.active = None;
                self.saved_draft = None;
            }
            pub(in crate::kagan::chat) fn changed(
                &mut self,
                text: &str,
                entries: &[String],
            ) -> bool {
                let Some(index) = self.active else {
                    return false;
                };
                if entries.get(index).is_some_and(|entry| entry == text) {
                    return false;
                }
                self.reset();
                true
            }
            fn can_navigate(&self, snapshot: &Snapshot<'_>) -> bool {
                if snapshot.modified || (snapshot.menu_open && self.active.is_none()) {
                    return false;
                }
                let at_end = snapshot.selection.start == snapshot.selection.end
                    && snapshot.selection.end == snapshot.text.len();
                if !at_end {
                    return false;
                }
                snapshot.text.is_empty()
                    || self
                        .active
                        .and_then(|index| snapshot.entries.get(index))
                        .is_some_and(|entry| entry == snapshot.text)
            }
            pub(in crate::kagan::chat) fn up(&mut self, snapshot: &Snapshot<'_>) -> Option<String> {
                if snapshot.entries.is_empty() || !self.can_navigate(snapshot) {
                    return None;
                }
                let next = if let Some(index) = self.active {
                    (index + 1).min(snapshot.entries.len() - 1)
                } else {
                    self.saved_draft = Some(snapshot.text.to_owned());
                    0
                };
                self.active = Some(next);
                Some(snapshot.entries[next].clone())
            }
            pub(in crate::kagan::chat) fn down(
                &mut self,
                snapshot: &Snapshot<'_>,
            ) -> Option<String> {
                let index = self.active?;
                if !self.can_navigate(snapshot) {
                    return None;
                }
                if index == 0 {
                    let draft = self.saved_draft.take().unwrap_or_default();
                    self.active = None;
                    return Some(draft);
                }
                let next = index - 1;
                let entry = snapshot.entries.get(next)?.clone();
                self.active = Some(next);
                Some(entry)
            }
        }
        #[cfg(test)]
        mod tests;
    }
    pub(super) mod state {
        pub(in crate::kagan::chat) struct Shown {
            pub(in crate::kagan::chat) turn: Turn,
            pub(in crate::kagan::chat) ready: bool,
            pub(in crate::kagan::chat) focused: bool,
            pub(in crate::kagan::chat) archived: bool,
        }
        #[derive(Clone, Copy)]
        pub(in crate::kagan::chat) enum Turn {
            Waiting,
            Answering,
            Stopped,
        }
    }
    mod words {
        use crate::design::{SpaceStep, geometry::composer as geo, space};
        use crate::kagan::chat::view::ChatView;
        use crate::theme::TypeScale as _;
        use crate::ui_observe::UiObserveExt as _;
        use crate::ui_registry::Facts;
        use gpui::{
            AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _,
            StatefulInteractiveElement as _, Styled as _, Window, div, px,
        };
        use kg_domain::ThreadStatus;
        use kg_kit::component::ActiveTheme as _;
        use kg_kit::component::tooltip::Tooltip;
        use kg_kit::component::{Icon, Sizable as _, h_flex};
        use kg_kit::icons::IconName;
        pub(in crate::kagan::chat) fn empty_text(view: &ChatView, cx: &App) -> String {
            let who = view.who(cx);
            if matches!(view.thread_state(cx), Some((ThreadStatus::Starting, _))) {
                return format!("Starting {who}…");
            }
            view.place(cx).map_or_else(
                || format!("{who} is ready."),
                |(folder, _)| format!("{who} is ready in {folder}."),
            )
        }
        pub(super) fn end_line(view: &ChatView, cx: &App) -> String {
            let who = view.who(cx);
            let client = crate::HostClient::global(cx);
            match client.stopped_line(&view.thread, cx) {
                Some(line) => format!("{who} {line}"),
                None => client
                    .end_line(&view.thread, cx)
                    .unwrap_or_else(|| format!("{who} is not running.")),
            }
        }
        pub(super) fn context_row(
            view: &mut ChatView,
            window: &mut Window,
            cx: &mut Context<ChatView>,
        ) -> Option<AnyElement> {
            let branch = view.place(cx).and_then(|(_, branch)| branch);
            let usage = view.transcript.usage;
            let project = crate::kagan::chat::project::chip(view, window, cx);
            if branch.is_none() && usage.is_none() && project.is_none() {
                return None;
            }
            Some(
                h_flex()
                    .id("chat-context")
                    .ui_container()
                    .items_center()
                    .gap(px(space(SpaceStep::Sm, cx)))
                    .px(px(space(SpaceStep::Xs, cx)))
                    .type_caption(cx)
                    .text_color(cx.theme().muted_foreground)
                    .children(project)
                    .children(branch.map(|branch| {
                        h_flex()
                            .id("chat-branch")
                            .ui_observe_as(Facts::label("Branch", branch.clone()))
                            .items_center()
                            .gap(px(space(SpaceStep::Xs, cx)))
                            .child(Icon::new(IconName::GitBranch).xsmall())
                            .child(
                                div()
                                    .max_w(px(geo::BRANCH_MAX))
                                    .text_ellipsis()
                                    .child(branch),
                            )
                            .into_any_element()
                    }))
                    .child(div().flex_1())
                    .children(usage.map(|(used, size)| usage_gauge(used, size)))
                    .into_any_element(),
            )
        }
        fn usage_gauge(used: u64, size: u64) -> AnyElement {
            let text = format!("{} / {}", ChatView::compact(used), ChatView::compact(size));
            let sentence = format!(
                "{} of {} tokens in context",
                ChatView::compact(used),
                ChatView::compact(size)
            );
            let tip = sentence.clone();
            div()
                .id("chat-usage")
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .ui_observe_as(Facts::label(sentence, text.clone()))
                .child(text)
                .into_any_element()
        }
    }
    use super::card;
    use super::embed;
    pub(super) use crate::design::geometry::composer::COLUMN;
    use crate::design::{self, SpaceStep, note::ComposerNote, space};
    use crate::kagan::chat::composer::state::{Shown, Turn};
    use crate::kagan::chat::view::{ActivePopover, BOX_ROWS, ChatView, ComposerMenu};
    use crate::kagan::controls::reported;
    use crate::ui_observe::UiObserveExt as _;
    use crate::ui_registry::Facts;
    use field::{boxed, controls_revealed};
    use gpui::{
        AnyElement, App, Bounds, Context, Focusable as _, InteractiveElement as _, IntoElement,
        ParentElement as _, Pixels, SharedString, StatefulInteractiveElement as _, Styled as _,
        Window, div, px,
    };
    use kg_domain::{Op, PendingInteraction, ThreadOp, ThreadStatus};
    use kg_kit::component::ActiveTheme as _;
    use kg_kit::component::tooltip::Tooltip;
    use kg_kit::component::{Icon, Sizable as _, h_flex, v_flex};
    use kg_kit::icons::IconName;
    use std::path::PathBuf;
    pub(super) use words::empty_text;
    use words::{context_row, end_line};
    impl ChatView {
        pub(super) fn choose(
            &mut self,
            option: String,
            value: String,
            action: Option<&crate::kagan::PersonAction>,
            cx: &mut Context<Self>,
        ) {
            let (name, picked) = self
                .transcript
                .options
                .iter()
                .find(|known| known.id == option)
                .map_or_else(
                    || (option.clone(), value.clone()),
                    |known| {
                        let picked = known
                            .values
                            .iter()
                            .find(|offered| offered.value == value)
                            .map_or_else(|| value.clone(), |offered| offered.name.clone());
                        (known.name.clone(), picked)
                    },
                );
            let op = Op::Thread(ThreadOp::Option {
                id: self.thread.clone(),
                option,
                value,
            });
            let choose = if kg_core::asks_person(&op) {
                let Some(action) = action else {
                    self.notice = Some(ComposerNote::failed(format!(
                        "Could not change {name} to {picked}: {}",
                        kg_domain::UI_PERSON_ONLY
                    )));
                    cx.notify();
                    return;
                };
                crate::kagan::dispatch::send_person_only(op, action, cx)
            } else {
                crate::kagan::dispatch::send(op, cx)
            };
            cx.spawn(async move |this, cx| {
                let Err(error) = choose.await else {
                    return;
                };
                _ = this.update(cx, |this, cx| {
                    this.notice = Some(ComposerNote::failed(format!(
                        "Could not change {name} to {picked}: {error}"
                    )));
                    cx.notify();
                });
            })
            .detach();
        }
    }
    const ARCHIVED: &str = "This thread is archived";
    impl Shown {
        pub(super) fn chip(&self) -> bool {
            self.turn.running() && !self.archived
        }
    }
    impl Turn {
        fn of(answering: bool, running: bool) -> Self {
            if answering {
                Self::Answering
            } else if running {
                Self::Waiting
            } else {
                Self::Stopped
            }
        }
        fn running(self) -> bool {
            !matches!(self, Self::Stopped)
        }
    }
    pub(super) fn bottom(
        view: &mut ChatView,
        answering: bool,
        running: bool,
        window: &mut Window,
        cx: &mut Context<ChatView>,
    ) -> AnyElement {
        if view.place == crate::kagan::chat::view::Place::Center {
            return composer(view, answering, running, window, cx);
        }
        if embed::boxed(&view.thread, cx).is_some_and(|owner| owner != cx.entity()) {
            return div().into_any_element();
        }
        if embed::centered(view, cx) {
            return embed::reply_in_center(cx.weak_entity());
        }
        composer(view, answering, running, window, cx)
    }
    pub(super) fn composer(
        view: &mut ChatView,
        answering: bool,
        running: bool,
        window: &mut Window,
        cx: &mut Context<ChatView>,
    ) -> AnyElement {
        let prompt = view.prompt.read(cx).value().to_string();
        let empty = prompt.trim().is_empty();
        let shown = Shown {
            turn: Turn::of(answering, running),
            ready: running
                && (!empty || !view.attachments.is_empty() || !view.thread_refs.is_empty())
                && view.sending.is_none(),
            focused: view.prompt.read(cx).focus_handle(cx).is_focused(window),
            archived: view.archived(cx),
        };
        let hint = hint_of(view, running, cx);
        let cards = view
            .cards
            .read(cx)
            .has_cards()
            .then(|| view.cards.clone().into_any_element());
        let queued = super::queue::rows(view, cx);
        let place = place(view, &shown, &hint, window, cx);
        let picker = super::picker::card(view, &cx.weak_entity(), cx);
        let switch = super::mode_switch::banner(view, cx);
        let prompt = view.prompt.clone();
        let measured = cx.weak_entity();
        v_flex()
            .flex_none()
            .px(px(space(SpaceStep::Lg, cx)))
            .pb(px(space(SpaceStep::Lg, cx)))
            .on_children_prepainted(move |bounds: Vec<Bounds<Pixels>>, _, cx| {
                let width = bounds.first().map(|column| column.size.width.as_f32());
                _ = measured.update(cx, |this, cx| {
                    if this.column == width {
                        return;
                    }
                    this.column = width;
                    prompt.update(cx, |prompt, cx| {
                        prompt.set_auto_grow(1, BOX_ROWS, cx);
                    });
                    let view = cx.entity_id();
                    cx.defer(move |cx| cx.notify(view));
                });
            })
            .child(
                v_flex()
                    .id("chat-column")
                    .ui_container()
                    .max_w(px(COLUMN))
                    .mx_auto()
                    .w_full()
                    .gap(px(space(SpaceStep::Sm, cx)))
                    .children(cards)
                    .children(queued)
                    .children(picker)
                    .children(switch)
                    .child(place)
                    .children(context_row(view, window, cx)),
            )
            .into_any_element()
    }
    fn hint_of(view: &ChatView, running: bool, cx: &App) -> String {
        if view.archived(cx) {
            return ARCHIVED.to_owned();
        }
        let prompt = view.prompt.read(cx).value().to_string();
        if running {
            view.command_hint(&prompt)
                .map_or_else(|| format!("Ask {}…", view.who(cx)), str::to_owned)
        } else {
            format!("{} Start it again to send.", end_line(view, cx))
        }
    }
    impl ChatView {
        pub(super) fn sync_placeholder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            let hint = hint_of(self, self.running(cx), cx);
            if self.prompt.read(cx).presentation().placeholder().as_ref() == hint.as_str() {
                return;
            }
            self.prompt
                .update(cx, |prompt, cx| prompt.set_placeholder(hint, window, cx));
        }
        pub(super) fn sync_overlays(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
            let asked = self.asked(cx).is_some();
            let question = self.waiting_question(cx);
            let archived = self.archived(cx);
            let chip = self.running(cx) && !archived;
            let drop = match &self.popover {
                Some(ActivePopover::Option(_)) => asked || question || archived,
                Some(ActivePopover::Composer(ComposerMenu::Mode(_))) => asked || question || !chip,
                Some(ActivePopover::Composer(ComposerMenu::Attach)) => question,
                Some(ActivePopover::Project(_)) => asked || question,
                Some(ActivePopover::Picker(_)) | None => false,
            };
            if drop {
                self.popover = None;
                if !question {
                    self.frame.focus_prompt = true;
                }
            }
        }
    }
    fn place(
        view: &mut ChatView,
        shown: &Shown,
        hint: &str,
        window: &mut Window,
        cx: &mut Context<ChatView>,
    ) -> AnyElement {
        let asked = view.asked(cx);
        let question = view.question(cx);
        match (asked, question) {
            (Some((asked, total)), _) => asked_card(view, asked, total, window, cx),
            (None, Some((asked, draft, collapsed))) => crate::kagan::ask_card::card(
                &asked,
                &draft,
                collapsed,
                crate::kagan::ask_card::Host::Chat(&cx.weak_entity()),
                window,
                cx,
            ),
            _ => {
                let revealed = controls_revealed(view, window, cx);
                let action = action(view, shown, window, cx);
                boxed(view, shown, hint, revealed, action, window, cx)
            }
        }
    }
    fn asked_card(
        view: &ChatView,
        mut asked: PendingInteraction,
        total: usize,
        window: &mut Window,
        cx: &mut Context<ChatView>,
    ) -> AnyElement {
        if total > 1 {
            asked.title = format!("{} · {} more waiting", asked.title, total - 1);
        }
        let (title, runs_in) = view.approval_detail(&asked.id, cx);
        card::approval_card(
            &asked,
            title.as_deref(),
            runs_in,
            &cx.weak_entity(),
            window,
            cx,
        )
    }
    fn action(
        view: &mut ChatView,
        shown: &Shown,
        window: &mut Window,
        cx: &mut Context<ChatView>,
    ) -> Option<AnyElement> {
        if shown.archived {
            return None;
        }
        if view.handoff.is_some() {
            return Some(super::handoff::submit_button(view, window, cx));
        }
        if matches!(view.thread_state(cx), Some((ThreadStatus::Stopping, _))) {
            let focus = crate::design::tab_stop(window, cx, "chat-stopping-focus");
            return Some(
                design::Button::secondary("chat-stopping", "Stopping…")
                    .disabled("Stopping…")
                    .focus(&focus)
                    .into_any_element(),
            );
        }
        if matches!(shown.turn, Turn::Answering) {
            let cancel_focus = crate::design::tab_stop(window, cx, "chat-cancel-focus");
            return Some(
                h_flex()
                    .items_center()
                    .gap(px(space(SpaceStep::Sm, cx)))
                    .child(reported(
                        "chat-cancel",
                        Facts {
                            focus: Some(cancel_focus.clone()),
                            ..Facts::button("Cancel")
                        },
                        design::IconButton::new(
                            "chat-cancel-button",
                            IconName::CircleStop,
                            "Cancel",
                        )
                        .tooltip("Cancel the agent's reply (Esc)")
                        .focus(&cancel_focus)
                        .on_click(cx.listener(|this, _, window, cx| this.cancel(window, cx))),
                    ))
                    .child(send(view, shown, window, cx))
                    .into_any_element(),
            );
        }
        if !shown.turn.running() {
            let focus = crate::design::tab_stop(window, cx, "chat-start-again-focus");
            return Some(
                design::Button::primary("chat-start-again", "Start again")
                    .tooltip("Start the agent again in this thread")
                    .focus(&focus)
                    .on_click(cx.listener(|this, _, window, cx| this.start_again(window, cx)))
                    .into_any_element(),
            );
        }
        Some(send(view, shown, window, cx))
    }
    fn send_tip(answering: bool, steer: &str) -> String {
        if answering {
            format!("Send (Enter) waits for the reply to end. {steer} steers it now.")
        } else {
            "Send (Enter). Shift+Enter adds a line.".to_owned()
        }
    }
    fn send(
        view: &mut ChatView,
        shown: &Shown,
        window: &mut Window,
        cx: &mut Context<ChatView>,
    ) -> AnyElement {
        let steer = if cfg!(target_os = "macos") {
            "Cmd+Enter"
        } else {
            "Ctrl+Enter"
        };
        let tip = send_tip(
            matches!(
                shown.turn,
                crate::kagan::chat::composer::state::Turn::Answering
            ),
            steer,
        );
        let focus = crate::design::tab_stop(window, cx, "chat-send-focus");
        let button = if view.sending.is_some() {
            design::IconButton::primary("chat-send-button", IconName::ArrowUp, "Send")
                .tooltip(tip)
                .focus(&focus)
                .loading()
                .into_any_element()
        } else if shown.ready {
            design::IconButton::primary("chat-send-button", IconName::ArrowUp, "Send")
                .tooltip(tip)
                .focus(&focus)
                .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx)))
                .into_any_element()
        } else {
            h_flex()
                .id("chat-send-button")
                .size(px(design::fixed::ICON_SLOT))
                .items_center()
                .justify_center()
                .rounded(cx.theme().radius)
                .border_1()
                .border_color(cx.theme().border)
                .text_color(crate::theme::disabled_ink(cx))
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .track_focus(&focus)
                .child(Icon::new(IconName::ArrowUp).xsmall())
                .into_any_element()
        };
        reported(
            "chat-send",
            Facts {
                disabled: !shown.ready,
                focus: Some(focus),
                ..Facts::button("Send")
            },
            button,
        )
        .mr(px(space(SpaceStep::Sm, cx)))
        .into_any_element()
    }
    impl ChatView {
        pub(super) fn folder(&self, cx: &App) -> Option<PathBuf> {
            let client = crate::HostClient::global(cx);
            let thread = client.thread(&self.thread, cx)?;
            let path = match thread.environment_id.as_ref() {
                Some(id) => client.environment(id, cx)?.path,
                None => client.project(&thread.project_id, cx)?.path,
            };
            Some(path)
        }
        fn place(&self, cx: &App) -> Option<(SharedString, Option<SharedString>)> {
            let thread = crate::HostClient::global(cx).thread(&self.thread, cx)?;
            let place = crate::kagan::place::of(&thread, cx)?;
            Some((place.folder(), place.branch()))
        }
        #[cfg(test)]
        pub(crate) fn pretend_sending(&mut self, cx: &mut Context<Self>) {
            self.sending = Some(cx.spawn(async move |_, _| std::future::pending::<()>().await));
            cx.notify();
        }
    }
    #[cfg(test)]
    mod tests {
        use super::send_tip;
        #[test]
        fn an_idle_box_never_says_send_waits_for_the_reply() {
            assert_eq!(
                send_tip(false, "Cmd+Enter"),
                "Send (Enter). Shift+Enter adds a line."
            );
            assert!(
                send_tip(true, "Cmd+Enter").starts_with("Send (Enter) waits for the reply to end.")
            );
        }
    }
}
pub(crate) mod draft {
    use crate::kagan::chat::view::Handoff;
    use gpui::{App, Global};
    use kg_domain::{Attachment, ThreadId};
    use std::collections::{BTreeMap, BTreeSet};
    #[derive(Default)]
    struct Drafts(BTreeMap<ThreadId, Draft>);
    impl Global for Drafts {}
    #[derive(Clone, Default)]
    pub(super) struct Draft {
        pub(super) text: String,
        pub(super) attachments: Vec<Attachment>,
        pub(super) thread_refs: Vec<ThreadId>,
        pub(super) handoff: Option<Handoff>,
    }
    impl Draft {
        fn empty(&self) -> bool {
            self.text.is_empty()
                && self.attachments.is_empty()
                && self.thread_refs.is_empty()
                && self.handoff.is_none()
        }
    }
    pub(super) fn of(thread: &ThreadId, cx: &App) -> Option<Draft> {
        cx.try_global::<Drafts>()?.0.get(thread).cloned()
    }
    pub(super) fn keep(
        thread: &ThreadId,
        text: String,
        attachments: Vec<Attachment>,
        cx: &mut App,
    ) {
        let kept = cx
            .try_global::<Drafts>()
            .and_then(|drafts: &Drafts| drafts.0.get(thread).cloned());
        let (thread_refs, handoff) = kept.map_or_else(
            || (Vec::new(), None),
            |draft| (draft.thread_refs, draft.handoff),
        );
        keep_all(thread, text, attachments, thread_refs, handoff, cx);
    }
    pub(super) fn clear(thread: &ThreadId, cx: &mut App) {
        cx.default_global::<Drafts>().0.remove(thread);
    }
    pub(super) fn keep_all(
        thread: &ThreadId,
        text: String,
        attachments: Vec<Attachment>,
        thread_refs: Vec<ThreadId>,
        handoff: Option<Handoff>,
        cx: &mut App,
    ) {
        let draft = Draft {
            text,
            attachments,
            thread_refs,
            handoff,
        };
        let drafts = cx.default_global::<Drafts>();
        if draft.empty() {
            drafts.0.remove(thread);
        } else {
            drafts.0.insert(thread.clone(), draft);
        }
    }
    pub(super) fn text(thread: &ThreadId, text: String, cx: &mut App) {
        let drafts = cx.default_global::<Drafts>();
        let Some(draft) = drafts.0.get_mut(thread) else {
            if !text.is_empty() {
                drafts.0.insert(
                    thread.clone(),
                    Draft {
                        text,
                        attachments: Vec::new(),
                        thread_refs: Vec::new(),
                        handoff: None,
                    },
                );
            }
            return;
        };
        draft.text = text;
        if draft.empty() {
            drafts.0.remove(thread);
        }
    }
    pub(crate) fn retain(known: &BTreeSet<ThreadId>, cx: &mut App) {
        cx.default_global::<Drafts>()
            .0
            .retain(|thread, _| known.contains(thread));
    }
    #[cfg(test)]
    pub(crate) fn text_of(thread: &ThreadId, cx: &App) -> Option<String> {
        of(thread, cx).map(|draft| draft.text)
    }
}
mod edit {
    mod branch {
        use crate::design::note::ComposerNote;
        use crate::kagan::chat::view::{ChatRequest, ChatView};
        use gpui::{App, Context, Window};
        use kg_domain::{Link, Op, OpResult, ThreadOp};
        impl ChatView {
            pub(in crate::kagan::chat) fn continue_from(
                &mut self,
                reply: u64,
                window: &mut Window,
                cx: &mut Context<Self>,
            ) {
                let id = self.thread.clone();
                self.run(
                    Op::Thread(ThreadOp::Continue {
                        id,
                        after: Some(reply),
                        title: None,
                    }),
                    window,
                    cx,
                    |this, result, _, cx| match result {
                        Ok(OpResult::Thread(record)) => {
                            this.notice = None;
                            cx.emit(ChatRequest::Select(record.id));
                        }
                        Ok(_) => {}
                        Err(error) => this.notice = Some(ComposerNote::failed(format!("{error}"))),
                    },
                );
            }
            fn has_fork_point(&self, seq: u64, cx: &App) -> bool {
                match crate::HostClient::global(cx).forks(&self.thread, cx) {
                    kg_domain::Forks::Session { before } => before.contains(&seq),
                    kg_domain::Forks::None => false,
                }
            }
            pub(super) fn is_acp_thread(&self, cx: &App) -> bool {
                crate::HostClient::global(cx)
                    .thread(&self.thread, cx)
                    .is_some_and(|thread| thread.link == Link::Acp)
            }
            fn is_fork_session(&self, cx: &App) -> bool {
                matches!(
                    crate::HostClient::global(cx).forks(&self.thread, cx),
                    kg_domain::Forks::Session { .. }
                )
            }
            fn thread_busy(&self, cx: &App) -> bool {
                crate::HostClient::global(cx)
                    .thread_state(&self.thread, cx)
                    .is_some_and(|(_, busy)| busy)
            }
            fn queue_empty(&self, cx: &App) -> bool {
                crate::HostClient::global(cx)
                    .queued(&self.thread, cx)
                    .is_empty()
            }
            pub(in crate::kagan::chat) fn can_edit(
                &self,
                seq: u64,
                role: kg_domain::Role,
                cx: &App,
            ) -> bool {
                if role != kg_domain::Role::User || self.archived(cx) || !self.is_acp_thread(cx) {
                    return false;
                }
                self.transcript
                    .messages()
                    .any(|(key, role)| key == seq && role == kg_domain::Role::User)
            }
            pub(in crate::kagan::chat) fn continue_after(&self, seq: u64, cx: &App) -> Option<u64> {
                if self.archived(cx) || !self.is_acp_thread(cx) {
                    return None;
                }
                let next = self
                    .transcript
                    .messages()
                    .filter(|(key, role)| *key > seq && *role == kg_domain::Role::User)
                    .map(|(key, _)| key)
                    .min()?;
                if !self.has_fork_point(next, cx) && self.is_fork_session(cx) {
                    return None;
                }
                Some(next)
            }
            pub(in crate::kagan::chat) fn can_continue_here(&self, seq: u64, cx: &App) -> bool {
                if self.archived(cx) || !self.is_acp_thread(cx) {
                    return false;
                }
                if self.continue_after(seq, cx).is_some() {
                    return true;
                }
                let tail = !self
                    .transcript
                    .messages()
                    .any(|(key, role)| key > seq && role == kg_domain::Role::User);
                tail && !self.thread_busy(cx) && self.queue_empty(cx)
            }
        }
    }
    mod confirm {
        use crate::design::note::ComposerNote;
        use crate::design::{SpaceStep, space};
        use crate::kagan::chat::part::model::RowKind;
        use crate::kagan::chat::view::{ChatView, EditTarget};
        use crate::kagan::controls::confirm_footer;
        use crate::ui_observe::UiObserveExt as _;
        use crate::ui_registry::Facts;
        use gpui::prelude::FluentBuilder as _;
        use gpui::{
            AppContext as _, Context, InteractiveElement as _, IntoElement, ParentElement as _,
            Styled as _, Window, div, px,
        };
        use kg_domain::{Op, Role, ThreadOp};
        use kg_kit::component::{ActiveTheme as _, v_flex};
        impl ChatView {
            pub(super) fn open_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
                if self.editing_loading() {
                    return;
                }
                let Some(seq) = self.editing_sent_seq() else {
                    return;
                };
                let (text, holds_files) = match self.editing.as_ref() {
                    Some(editing) => {
                        let text = editing.text.read(cx).value().trim().to_owned();
                        let holds_files = matches!(&editing.target, EditTarget::Sent { staged, .. } if !staged.is_empty());
                        (text, holds_files)
                    }
                    None => return,
                };
                if text.is_empty() && !holds_files {
                    self.notice = Some(ComposerNote::hint("A message needs text or a file."));
                    cx.notify();
                    return;
                }
                let turns = self.turn_starts.iter().filter(|at| **at >= seq).count();
                let agent_replies = self
            .transcript
            .rows
            .iter()
            .filter(|row| {
                row.id > seq
                    && matches!(&row.kind, RowKind::Message { role, .. } if *role == Role::Agent)
            })
            .count();
                let replies = if turns > 0 { turns } else { agent_replies };
                let has_work = self.transcript.rows.iter().any(|row| {
                    row.id > seq
                        && matches!(
                            &row.kind,
                            RowKind::Turn(_) | RowKind::Work(_) | RowKind::Bundle(_)
                        )
                });
                let waiting = crate::HostClient::global(cx).queued(&self.thread, cx).len();
                let weak = cx.weak_entity();
                let prompt = cx.new(|_| ConfirmPrompt {
                    replies: (replies > 0).then(|| {
                        if replies == 1 {
                            "1 reply after it leaves this thread.".to_owned()
                        } else {
                            format!("{replies} replies after it leave this thread.")
                        }
                    }),
                    files: replies > 0 || has_work,
                    waiting,
                });
                let focus = cx.focus_handle().tab_stop(true);
                let confirm_focus = focus.clone();
                let cancel_weak = weak.clone();
                let shown = prompt.clone();
                let ok = weak.clone();
                crate::design::modal::Modal::new()
                    .title("Edit and rerun this message?")
                    .body(move |_, _| shown.clone().into_any_element())
                    .footer(move |_, cx| {
                        confirm_footer(
                            "edit-rerun",
                            "Edit and rerun",
                            &confirm_focus,
                            cx.theme().danger,
                            cx.theme().danger_foreground,
                            cx,
                        )
                        .into_any_element()
                    })
                    .on_ok(move |window, cx| {
                        _ = ok.update(cx, |this, cx| {
                            crate::kagan::person::with_person_action(|action| {
                                this.confirm_sent(action, window, cx);
                            });
                        });
                        true
                    })
                    .on_cancel(move |window, cx| {
                        _ = cancel_weak.update(cx, |this, cx| this.refocus_editor(window, cx));
                        true
                    })
                    .open(window, cx);
            }
            fn confirm_sent(
                &mut self,
                action: &crate::kagan::PersonAction,
                window: &mut Window,
                cx: &mut Context<Self>,
            ) {
                let Some(seq) = self.editing_sent_seq() else {
                    return;
                };
                let Some(editing) = self.editing.as_ref() else {
                    return;
                };
                let text = editing.text.read(cx).value().trim().to_owned();
                let holds_files = matches!(&editing.target, EditTarget::Sent { staged, .. } if !staged.is_empty());
                if text.is_empty() && !holds_files {
                    self.notice = Some(ComposerNote::hint("A message needs text or a file."));
                    cx.notify();
                    return;
                }
                if self.sending.is_some() {
                    return;
                }
                let sent = crate::kagan::dispatch::send_person_only(
                    Op::Thread(ThreadOp::EditSent {
                        id: self.thread.clone(),
                        seq,
                        text,
                    }),
                    action,
                    cx,
                );
                self.await_run(
                    Some(sent),
                    window,
                    cx,
                    Box::new(|this, result, _, cx| match result {
                        Ok(_) => {
                            let finished = this.editing_sent_seq();
                            this.notice = None;
                            this.editing = None;
                            if let Some(finished) = finished {
                                this.remeasure_row(finished, cx);
                            }
                            cx.notify();
                        }
                        Err(error) => this.notice = Some(ComposerNote::failed(format!("{error}"))),
                    }),
                );
            }
        }
        struct ConfirmPrompt {
            replies: Option<String>,
            files: bool,
            waiting: usize,
        }
        impl gpui::Render for ConfirmPrompt {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let waiting = (self.waiting > 0).then(|| {
                    if self.waiting == 1 {
                        "1 waiting message sends after it.".to_owned()
                    } else {
                        format!("{} waiting messages send after it.", self.waiting)
                    }
                });
                v_flex()
                    .id("edit-rerun-prompt")
                    .gap(px(space(SpaceStep::Xs, cx)))
                    .when_some(self.replies.clone(), |column, line| {
                        column.child(
                            div()
                                .id("edit-rerun-replies")
                                .ui_observe_as(Facts::label(line.clone(), line.clone()))
                                .child(line),
                        )
                    })
                    .when(self.files, |column| {
                        column.child(
                            div()
                                .id("edit-rerun-files")
                                .ui_observe_as(Facts::label(
                                    "Files the agent changed stay in the folder.",
                                    "Files the agent changed stay in the folder.",
                                ))
                                .child("Files the agent changed stay in the folder."),
                        )
                    })
                    .when_some(waiting, |column, line| {
                        column.child(
                            div()
                                .id("edit-rerun-waiting")
                                .ui_observe_as(Facts::label(line.clone(), line.clone()))
                                .child(line),
                        )
                    })
                    .into_any_element()
            }
        }
    }
    use crate::design::note::ComposerNote;
    use crate::design::{Button, SpaceStep, space};
    use crate::kagan::chat::part::model::{RowKind, Staged};
    use crate::kagan::chat::view::{ChatView, EditTarget, Editing};
    use crate::theme::TypeScale as _;
    use crate::ui_observe::UiObserveExt as _;
    use crate::ui_registry::Facts;
    use gpui::prelude::FluentBuilder as _;
    use gpui::{
        AnyElement, App, AppContext as _, Context, Entity, Focusable as _, InteractiveElement as _,
        IntoElement, ParentElement as _, SharedString, Styled as _, WeakEntity, Window, div, px,
    };
    use kg_domain::{Op, ThreadOp};
    use kg_kit::component::input::{InputEvent, Textarea, TextareaState};
    use kg_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
    impl Editing {
        pub(super) fn queued_id(&self) -> Option<u64> {
            match self.target {
                EditTarget::Queued(message) => Some(message),
                EditTarget::Sent { .. } => None,
            }
        }
        pub(super) fn sent_seq(&self) -> Option<u64> {
            match self.target {
                EditTarget::Sent { seq, .. } => Some(seq),
                EditTarget::Queued(_) => None,
            }
        }
    }
    struct Card {
        id: &'static str,
        text_id: &'static str,
        header: Option<&'static str>,
        caption: Option<&'static str>,
        files: Option<AnyElement>,
        cancel: AnyElement,
        confirm: AnyElement,
    }
    fn card(text: &Entity<TextareaState>, card: Card, cx: &mut App) -> AnyElement {
        let value: SharedString = text.read(cx).value();
        let focus = text.read(cx).focus_handle(cx);
        v_flex()
            .id(card.id)
            .ui_container()
            .w_full()
            .gap(px(space(SpaceStep::Xs, cx)))
            .p(px(space(SpaceStep::Sm, cx)))
            .border_1()
            .border_color(cx.theme().border)
            .rounded(cx.theme().radius)
            .bg(cx.theme().secondary)
            .when_some(card.header, |column, header| {
                column.child(
                    div()
                        .id(format!("{id}-header", id = card.id))
                        .ui_observe_as(Facts::label(header, header))
                        .type_caption(cx)
                        .text_color(cx.theme().muted_foreground)
                        .child(header),
                )
            })
            .when_some(card.caption, |column, caption| {
                column.child(
                    div()
                        .id(format!("{id}-caption", id = card.id))
                        .ui_observe_as(Facts::label(caption, caption))
                        .type_caption(cx)
                        .text_color(cx.theme().muted_foreground)
                        .child(caption),
                )
            })
            .child(
                div()
                    .id(card.text_id)
                    .ui_observe_as(Facts {
                        role: gpui::Role::TextInput,
                        name: "Edit message".into(),
                        value: Some(value),
                        disabled: false,
                        selected: None,
                        focus: Some(focus),
                        hint: None,
                    })
                    .child(
                        Textarea::new(text)
                            .bordered(false)
                            .appearance(false)
                            .text_size(px(crate::theme::type_caption(cx)))
                            .small(),
                    ),
            )
            .children(card.files)
            .child(
                h_flex()
                    .justify_end()
                    .gap(px(space(SpaceStep::Sm, cx)))
                    .child(card.cancel)
                    .child(card.confirm),
            )
            .into_any_element()
    }
    impl ChatView {
        pub(super) fn editing_sent_seq(&self) -> Option<u64> {
            self.editing.as_ref().and_then(Editing::sent_seq)
        }
        fn editing_loading(&self) -> bool {
            self.sending.is_some()
        }
        fn row_index(&self, seq: u64) -> Option<usize> {
            self.transcript.rows.iter().position(|row| row.id == seq)
        }
        fn remeasure_row(&mut self, seq: u64, cx: &mut Context<Self>) {
            if let Some(index) = self.row_index(seq) {
                self.row_changed(index, cx);
            }
        }
        pub(super) fn draw_queued_editor(&self, cx: &mut Context<Self>) -> AnyElement {
            let Some(editing) = self.editing.as_ref() else {
                return div().into_any_element();
            };
            if editing.queued_id().is_none() {
                return div().into_any_element();
            }
            let text = editing.text.clone();
            let loading = self.editing_loading();
            let cancel = Button::quiet("chat-queue-cancel", "Cancel")
                .tooltip("Keep this message as it was")
                .on_click(cx.listener(|this, _, _, cx| this.stop_editing(cx)))
                .into_any_element();
            let confirm = if loading {
                Button::secondary("chat-queue-save", "Save")
                    .loading()
                    .into_any_element()
            } else {
                Button::secondary("chat-queue-save", "Save")
                    .tooltip("Send this text when the reply ends")
                    .on_click(cx.listener(|this, _, window, cx| this.save_queued(window, cx)))
                    .into_any_element()
            };
            let escape_weak = cx.weak_entity();
            div()
                .child(card(
                    &text,
                    Card {
                        id: "chat-queue-edit",
                        text_id: "chat-queue-edit-text",
                        header: None,
                        caption: None,
                        files: None,
                        cancel,
                        confirm,
                    },
                    cx,
                ))
                .on_key_down(move |event: &gpui::KeyDownEvent, _, cx| {
                    if event.keystroke.key.as_str() == "escape" {
                        _ = escape_weak.update(cx, ChatView::stop_editing);
                        cx.stop_propagation();
                    }
                })
                .into_any_element()
        }
        pub(super) fn draw_sent_editor(
            weak: &WeakEntity<Self>,
            seq: u64,
            window: &mut Window,
            cx: &mut App,
        ) -> AnyElement {
            let Some((text, staged)) = weak
                .read_with(cx, |this, _| {
                    this.editing.as_ref().and_then(|editing| {
                        (editing.sent_seq() == Some(seq)).then(|| {
                            (
                                editing.text.clone(),
                                match &editing.target {
                                    EditTarget::Sent { staged, .. } => staged.clone(),
                                    EditTarget::Queued(_) => Vec::new(),
                                },
                            )
                        })
                    })
                })
                .ok()
                .flatten()
            else {
                return div().into_any_element();
            };
            let loading = weak
                .read_with(cx, |this, _| this.editing_loading())
                .unwrap_or(false);
            let words = text.read(cx).value().to_string();
            let refs = super::part::refs_of(&words);
            let files = super::message::file_chips(seq, &refs, &staged, weak, window, cx);
            let cancel_weak = weak.clone();
            let cancel = if loading {
                Button::quiet("chat-edit-cancel", "Cancel")
                    .disabled("Editing…")
                    .into_any_element()
            } else {
                Button::quiet("chat-edit-cancel", "Cancel")
                    .tooltip("Keep this message as it was")
                    .on_click(move |_, window, cx| {
                        _ = cancel_weak.update(cx, |this, cx| {
                            this.stop_and_focus(seq, window, cx);
                        });
                    })
                    .into_any_element()
            };
            let rerun_weak = weak.clone();
            let confirm = if loading {
                Button::secondary("chat-edit-rerun", "Edit and rerun…")
                    .loading()
                    .into_any_element()
            } else {
                Button::secondary("chat-edit-rerun", "Edit and rerun…")
                    .tooltip("Rerun this message with the new text")
                    .on_click(move |_, window, cx| {
                        _ = rerun_weak.update(cx, |this, cx| this.open_confirm(window, cx));
                    })
                    .into_any_element()
            };
            let escape_weak = weak.clone();
            div()
                .child(card(
                    &text,
                    Card {
                        id: "chat-edit",
                        text_id: "chat-edit-text",
                        header: Some("Editing message"),
                        caption: Some("Later replies leave this thread. Files stay as they are."),
                        files,
                        cancel,
                        confirm,
                    },
                    cx,
                ))
                .on_key_down(move |event: &gpui::KeyDownEvent, window, cx| {
                    if event.keystroke.key.as_str() == "escape" {
                        _ = escape_weak.update(cx, |this, cx| {
                            this.stop_and_focus(seq, window, cx);
                        });
                        cx.stop_propagation();
                    }
                })
                .into_any_element()
        }
        pub(super) fn start_queued(
            &mut self,
            message: u64,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            let Some(row) = crate::HostClient::global(cx)
                .queued(&self.thread, cx)
                .into_iter()
                .find(|row| row.id == message)
            else {
                return;
            };
            let text = cx.new(|cx| {
                let mut text = TextareaState::new(window, cx).auto_grow(1, 6);
                text.insert(row.text, window, cx);
                text
            });
            let focus = text.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
            let watch = cx.subscribe_in(&text, window, |this, _, event, window, cx| {
                this.edited(event, cx);
                if let InputEvent::PressEnter {
                    shift: false,
                    secondary: false,
                } = event
                {
                    this.save_queued(window, cx);
                }
            });
            self.editing = Some(Editing {
                target: EditTarget::Queued(message),
                text,
                _watch: watch,
            });
            cx.notify();
        }
        pub(super) fn start_sent_here(
            &mut self,
            seq: u64,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            let found = self.transcript.rows.iter().find_map(|row| match &row.kind {
                RowKind::Message {
                    role, text, staged, ..
                } if row.id == seq && *role == kg_domain::Role::User => {
                    Some((text.to_string(), staged.clone()))
                }
                _ => None,
            });
            let Some((text_value, staged)) = found else {
                return;
            };
            self.start_sent(seq, text_value, staged, window, cx);
        }
        fn start_sent(
            &mut self,
            seq: u64,
            text_value: String,
            staged: Vec<Staged>,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            let previous = self.editing_sent_seq();
            let text = cx.new(|cx| {
                let mut text = TextareaState::new(window, cx).auto_grow(1, 8);
                text.insert(text_value, window, cx);
                let end = text.value().len();
                text.set_selected_range(end..end, cx);
                text
            });
            let focus = text.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
            let watch = cx.subscribe_in(&text, window, |this, _, event, window, cx| {
                this.edited(event, cx);
                if matches!(event, InputEvent::Change)
                    && let Some(open) = this.editing_sent_seq()
                {
                    this.remeasure_row(open, cx);
                }
                if let InputEvent::PressEnter {
                    shift: false,
                    secondary: false,
                } = event
                {
                    this.open_confirm(window, cx);
                }
            });
            self.editing = Some(Editing {
                target: EditTarget::Sent { seq, staged },
                text,
                _watch: watch,
            });
            if previous != Some(seq)
                && let Some(previous) = previous
            {
                self.remeasure_row(previous, cx);
            }
            self.remeasure_row(seq, cx);
            cx.notify();
        }
        pub(super) fn stop_editing(&mut self, cx: &mut Context<Self>) {
            let previous = self.editing_sent_seq();
            self.editing = None;
            if let Some(previous) = previous {
                self.remeasure_row(previous, cx);
            }
            cx.notify();
        }
        fn stop_and_focus(&mut self, seq: u64, window: &mut Window, cx: &mut Context<Self>) {
            if self.editing_loading() {
                return;
            }
            self.stop_editing(cx);
            cx.defer_in(window, move |this, window, cx| {
                this.focus_message(seq, window, cx);
            });
        }
        fn focus_message(&self, seq: u64, window: &mut Window, cx: &mut Context<Self>) {
            if let Some(focus) = self.message_focus.get(&seq) {
                window.focus(focus, cx);
            }
        }
        fn refocus_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            if let Some(editing) = self.editing.as_ref() {
                let focus = editing.text.read(cx).focus_handle(cx);
                window.focus(&focus, cx);
            }
            cx.notify();
        }
        pub(super) fn save_queued(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            let Some(editing) = self.editing.as_ref() else {
                return;
            };
            let Some(message) = editing.queued_id() else {
                return;
            };
            let text = editing.text.read(cx).value().trim().to_owned();
            let holds_files = crate::HostClient::global(cx)
                .queued(&self.thread, cx)
                .iter()
                .find(|row| row.id == message)
                .is_some_and(|row| !row.attachments.is_empty());
            if text.is_empty() && !holds_files {
                self.notice = Some(ComposerNote::hint("A message needs text or a file."));
                cx.notify();
                return;
            }
            self.run(
                Op::Thread(ThreadOp::EditQueued {
                    id: self.thread.clone(),
                    message,
                    text,
                }),
                window,
                cx,
                |this, result, _, cx| match result {
                    Ok(_) => {
                        this.notice = None;
                        this.editing = None;
                        cx.notify();
                    }
                    Err(error) => this.notice = Some(ComposerNote::failed(format!("{error}"))),
                },
            );
        }
        fn edited(&mut self, event: &InputEvent, cx: &mut Context<Self>) {
            if matches!(event, InputEvent::Change) {
                self.notice = None;
                cx.notify();
            }
        }
        fn pick_target(&self, candidates: Vec<u64>, window: &Window) -> Option<u64> {
            let focused = candidates.iter().copied().find(|seq| {
                self.message_focus
                    .get(seq)
                    .is_some_and(|focus| focus.is_focused(window))
            });
            focused.or(candidates.into_iter().max())
        }
        pub(super) fn edit_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            let candidates: Vec<u64> = self
                .transcript
                .messages()
                .filter(|(key, role)| {
                    *role == kg_domain::Role::User && self.can_edit(*key, *role, cx)
                })
                .map(|(key, _)| key)
                .collect();
            let Some(target) = self.pick_target(candidates, window) else {
                let hint = edit_hint(self.archived(cx), self.is_acp_thread(cx));
                self.notice = Some(ComposerNote::hint(hint));
                cx.notify();
                return;
            };
            self.start_sent_here(target, window, cx);
        }
        pub(super) fn continue_thread(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            let candidates: Vec<u64> = self
                .transcript
                .messages()
                .filter(|(key, role)| {
                    *role == kg_domain::Role::Agent && self.can_continue_here(*key, cx)
                })
                .map(|(key, _)| key)
                .collect();
            let Some(target) = self.pick_target(candidates, window) else {
                self.notice = Some(ComposerNote::hint("Nothing to continue yet."));
                cx.notify();
                return;
            };
            self.continue_from(target, window, cx);
        }
    }
    fn edit_hint(archived: bool, acp: bool) -> &'static str {
        if archived {
            "This thread is archived; open it to edit its messages."
        } else if !acp {
            "This agent cannot fork this conversation."
        } else {
            "Nothing to edit yet."
        }
    }
    #[cfg(test)]
    mod tests {
        use super::edit_hint;
        #[test]
        fn edit_hint_names_why_there_is_nothing_to_edit() {
            assert_eq!(
                edit_hint(true, true),
                "This thread is archived; open it to edit its messages."
            );
            assert_eq!(
                edit_hint(false, false),
                "This agent cannot fork this conversation."
            );
            assert_eq!(edit_hint(false, true), "Nothing to edit yet.");
        }
    }
}
mod embed {
    use super::composer::COLUMN;
    use crate::design;
    use crate::design::geometry::chat::EMBED_INSET;
    use crate::kagan::chat::view::{ChatRequest, ChatView};
    use crate::kagan::main_window;
    use gpui::{
        AnyElement, App, Entity, Global, IntoElement, ParentElement as _, Styled as _, WeakEntity,
        div, px,
    };
    use kg_domain::ThreadId;
    use kg_kit::component::v_flex;
    #[derive(Default)]
    struct Embeds {
        chats: Vec<(ThreadId, WeakEntity<ChatView>)>,
    }
    impl Global for Embeds {}
    pub(super) fn register(thread: &ThreadId, chat: WeakEntity<ChatView>, cx: &mut App) {
        let embeds = cx.default_global::<Embeds>();
        embeds.chats.retain(|(_, seen)| seen.upgrade().is_some());
        embeds.chats.push((thread.clone(), chat));
    }
    pub(crate) fn boxed(thread: &ThreadId, cx: &App) -> Option<Entity<ChatView>> {
        cx.try_global::<Embeds>()?
            .chats
            .iter()
            .filter(|(seen, _)| seen == thread)
            .find_map(|(_, chat)| chat.upgrade())
    }
    pub(crate) fn shown_threads(center: Option<&ThreadId>, cx: &App) -> Vec<ThreadId> {
        let mut threads: Vec<ThreadId> = center.cloned().into_iter().collect();
        if let Some(embeds) = cx.try_global::<Embeds>() {
            threads.extend(
                embeds
                    .chats
                    .iter()
                    .filter(|(_, chat)| chat.upgrade().is_some())
                    .map(|(id, _)| id.clone()),
            );
        }
        threads
    }
    pub(super) fn centered(chat: &ChatView, cx: &App) -> bool {
        main_window::front(cx)
            .and_then(|(_, kagan)| kagan.read(cx).shown_chat())
            .is_some_and(|center| center.read(cx).thread() == &chat.thread)
    }
    pub(super) fn reply_in_center(chat: WeakEntity<ChatView>) -> AnyElement {
        v_flex()
            .flex_none()
            .px(px(EMBED_INSET))
            .pb(px(EMBED_INSET))
            .child(
                div().max_w(px(COLUMN)).mx_auto().w_full().child(
                    design::Button::secondary("chat-reply-in-center", "Reply in the center")
                        .tooltip("Focus the prompt box in the center")
                        .on_click(move |_, _, cx| {
                            _ = chat.update(cx, |_, cx| cx.emit(ChatRequest::FocusWork));
                        }),
                ),
            )
            .into_any_element()
    }
}
#[cfg(feature = "desktop")]
mod fence {
    use crate::theme::{SpaceStep, fixed, radius, space, type_mono};
    use crate::ui_observe::UiObserveExt as _;
    use crate::ui_registry::Facts;
    use gpui::{
        AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, Role,
        Styled as _, div, px,
    };
    use kg_kit::base::text::{MarkdownNode, markdown_ast};
    use kg_kit::component::ActiveTheme as _;
    use std::any::Any;
    pub(super) fn closed(fence: &str) -> bool {
        let Some(marker) = fence.trim_start().chars().next() else {
            return false;
        };
        if !matches!(marker, '`' | '~') {
            return false;
        }
        fence
            .lines()
            .rev()
            .find(|line| !line.trim().is_empty())
            .is_some_and(|line| {
                let line = line.trim();
                line.len() >= 3 && line.chars().all(|c| c == marker)
            })
    }
    pub(super) fn claim<T>(
        name: &'static str,
        label: &str,
        node: &markdown_ast::Node,
        source: &str,
        base: usize,
        matches: impl FnOnce(&str) -> bool,
        data: impl FnOnce(usize, usize, Option<String>) -> T,
    ) -> Option<MarkdownNode>
    where
        T: Any + Send + Sync + 'static,
    {
        let markdown_ast::Node::Code(code) = node else {
            return None;
        };
        if !code.lang.as_deref().is_some_and(matches)
            || code
                .meta
                .as_deref()
                .is_some_and(|meta| !meta.trim().is_empty())
        {
            return None;
        }
        let position = node.position()?;
        let fence = source.get(position.start.offset..position.end.offset)?;
        if !closed(fence) {
            return None;
        }
        let bytes = code.value.len();
        let body = (bytes <= fixed::PROTOTYPE_BYTES).then(|| code.value.clone());
        Some(
            MarkdownNode::new(name, data(base + position.start.offset, bytes, body))
                .text(code.value.clone())
                .markdown(fence)
                .accessibility_label(label),
        )
    }
    pub(super) fn source_block(
        id: ElementId,
        label: &'static str,
        text: &str,
        cx: &App,
    ) -> AnyElement {
        div()
            .id(id)
            .ui_observe_as(Facts {
                role: Role::Label,
                ..Facts::button(label)
            })
            .w_full()
            .min_w_0()
            .p(px(space(SpaceStep::Sm, cx)))
            .rounded(px(radius(cx)))
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().secondary)
            .font_family(cx.theme().mono_font_family.clone())
            .text_size(px(type_mono(cx)))
            .child(text.to_owned())
            .into_any_element()
    }
}
mod handoff {
    use crate::design::note::ComposerNote;
    use crate::design::{self, IconButton, SpaceStep, control_height, space};
    use crate::kagan::chat::view::{ChatRequest, ChatView, Handoff};
    use crate::kagan::controls::reported;
    use crate::theme::TypeScale as _;
    use crate::ui_observe::UiObserveExt as _;
    use crate::ui_registry::Facts;
    use gpui::{
        AnyElement, App, Context, Focusable as _, InteractiveElement as _, IntoElement,
        ParentElement as _, Styled as _, WeakEntity, Window, div, px, svg,
    };
    use kg_domain::{
        EnvironmentSpec, Link, Op, OptionChoice, ProjectKind, Run, ThreadOp, ThreadOptionValue,
    };
    use kg_kit::component::ActiveTheme as _;
    use kg_kit::component::{Icon, Sizable as _, h_flex};
    use kg_kit::icons::IconName;
    const SEED: &str = "Continue from ";
    impl ChatView {
        pub(super) fn enter_handoff(
            &mut self,
            provider: String,
            provider_label: String,
            model: Option<ThreadOptionValue>,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            if !self.thread_refs.contains(&self.thread) {
                self.thread_refs.insert(0, self.thread.clone());
            }
            let seeded = if let Some(current) = self.handoff.as_mut() {
                current.provider = provider;
                current.provider_label = provider_label;
                current.model = model;
                if self.prompt.read(cx).value().trim().is_empty() {
                    current.auto_seeded_prefix = true;
                    true
                } else {
                    false
                }
            } else {
                let empty = self.prompt.read(cx).value().trim().is_empty();
                self.handoff = Some(Handoff {
                    provider,
                    provider_label,
                    model,
                    source_thread: self.thread.clone(),
                    auto_seeded_prefix: empty,
                });
                empty
            };
            if seeded {
                self.set_draft(SEED.into(), window, cx);
            }
            self.save_composer(cx);
            self.close_option_menu(window, cx);
            let focus = self.prompt.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
            cx.notify();
        }
        pub(super) fn exit_handoff(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            let Some(handoff) = self.handoff.take() else {
                return;
            };
            self.thread_refs.retain(|id| *id != handoff.source_thread);
            if handoff.auto_seeded_prefix && self.prompt.read(cx).value().trim() == SEED.trim() {
                self.history.reset();
                self.prompt
                    .update(cx, |prompt, cx| prompt.set_value("", window, cx));
            }
            self.save_composer(cx);
            cx.notify();
        }
        pub(super) fn dismiss_handoff(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            self.exit_handoff(window, cx);
            let focus = self.prompt.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
        }
        pub(super) fn after_ref_removed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            let gone = self
                .handoff
                .as_ref()
                .is_some_and(|handoff| !self.thread_refs.contains(&handoff.source_thread));
            if gone {
                self.exit_handoff(window, cx);
            }
        }
        pub(super) fn submit_handoff(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            if self.sending.is_some() {
                return;
            }
            let Some(handoff) = self.handoff.clone() else {
                return;
            };
            let Some((text, attachments)) = self.composition(cx) else {
                return;
            };
            let Some((project_id, environment)) = self.handoff_target(cx) else {
                return;
            };
            let options = handoff
                .model
                .as_ref()
                .map(|model| OptionChoice {
                    id: "model".into(),
                    value: model.value.clone(),
                })
                .into_iter()
                .collect::<Vec<_>>();
            let run = Op::Thread(ThreadOp::Run(Box::new(Run {
                project_id,
                program: handoff.provider,
                link: Link::Acp,
                title: None,
                environment,
                visibility: None,
                parent_thread_id: None,
                quiet: false,
                lifecycle_owner_thread_id: None,
                options,
                metadata: None,
                prompt: None,
                prompt_file: None,
            })));
            let sent = if kg_core::asks_person(&run) {
                crate::kagan::person::with_person_action(|action| {
                    crate::kagan::dispatch::send_person_only(run, action, cx)
                })
                .unwrap_or_else(|| {
                    gpui::Task::ready(Err(kg_domain::OpError::Invalid(
                        kg_domain::UI_PERSON_ONLY.into(),
                    )))
                })
            } else {
                crate::kagan::dispatch::send(run, cx)
            };
            let source = self.thread.clone();
            self.sending = Some(cx.spawn_in(window, async move |this, cx| {
                let launched = sent.await;
                let started = match launched {
                    Ok(kg_domain::OpResult::Thread(started)) => started,
                    failed => {
                        let note = match failed {
                            Err(error) => format!("{error}"),
                            Ok(_) => "The new thread did not start.".into(),
                        };
                        _ = this.update_in(cx, |this, _, cx| {
                            this.sending = None;
                            this.notice = Some(ComposerNote::failed(note));
                            cx.notify();
                        });
                        return;
                    }
                };
                let id = started.id.clone();
                let input = Op::Thread(ThreadOp::Input {
                    id: id.clone(),
                    terminal: None,
                    text,
                    attachments,
                });
                let Ok(sent) = cx.update(|_, cx| crate::kagan::dispatch::send(input, cx)) else {
                    return;
                };
                let result = sent.await;
                _ = this.update_in(cx, |this, window, cx| {
                    this.settle_handoff(id, result, &source, window, cx);
                });
            }));
        }
        fn handoff_target(&self, cx: &App) -> Option<(kg_domain::ProjectId, EnvironmentSpec)> {
            let client = crate::HostClient::global(cx);
            client.thread(&self.thread, cx).map(|record| {
                let reuse = record.environment_id.as_ref().and_then(|environment_id| {
                    client
                        .environment(environment_id, cx)
                        .filter(|env| {
                            env.project_id == record.project_id
                                && env.status == kg_domain::EnvironmentStatus::Ready
                        })
                        .map(|_| EnvironmentSpec::Reuse {
                            environment_id: environment_id.clone(),
                        })
                });
                let environment = reuse.unwrap_or_else(|| {
                    let personal = client
                        .project(&record.project_id, cx)
                        .is_some_and(|project| project.kind == ProjectKind::Personal);
                    if personal {
                        EnvironmentSpec::Personal
                    } else {
                        EnvironmentSpec::ProjectDefault
                    }
                });
                (record.project_id, environment)
            })
        }
        fn settle_handoff(
            &mut self,
            id: kg_domain::ThreadId,
            result: Result<kg_domain::OpResult, kg_domain::OpError>,
            source: &kg_domain::ThreadId,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            self.sending = None;
            match result {
                Ok(_) => {
                    self.notice = None;
                    self.handoff = None;
                    self.thread_refs.clear();
                    self.history.reset();
                    self.clear_attachments(cx);
                    self.prompt
                        .update(cx, |prompt, cx| prompt.set_value("", window, cx));
                    super::draft::clear(source, cx);
                    cx.emit(ChatRequest::Select(id));
                }
                Err(error) => {
                    self.notice = Some(ComposerNote::failed(format!("{error}")));
                }
            }
            cx.notify();
        }
    }
    pub(super) fn mark(provider: &str, cx: &App) -> AnyElement {
        let path = crate::kagan::picker::mark::command_mark(provider);
        match path {
            Some(path) => div()
                .flex_shrink_0()
                .child(
                    svg()
                        .path(path)
                        .size(px(design::fixed::MARK_SLOT))
                        .text_color(cx.theme().foreground),
                )
                .into_any_element(),
            None => Icon::new(IconName::ArrowRight)
                .xsmall()
                .text_color(cx.theme().muted_foreground)
                .into_any_element(),
        }
    }
    pub(super) fn bar(
        view: &ChatView,
        window: &mut Window,
        cx: &mut Context<ChatView>,
    ) -> Option<AnyElement> {
        let handoff = view.handoff.clone()?;
        let focus = crate::design::tab_stop(window, cx, "chat-handoff-dismiss-focus");
        let weak = cx.weak_entity();
        let mut caption = format!("· {}", handoff.provider_label);
        if let Some(model) = &handoff.model {
            caption = format!("{caption} · {}", model.name);
        }
        let right = h_flex().items_center().child(reported(
            "chat-handoff-dismiss",
            Facts {
                focus: Some(focus.clone()),
                ..Facts::button("Cancel handoff")
            },
            IconButton::new("chat-handoff-dismiss-button", IconName::X, "Cancel handoff")
                .tooltip("Cancel handoff")
                .focus(&focus)
                .on_click(move |_, window, cx| {
                    _ = weak.update(cx, |this, cx| this.dismiss_handoff(window, cx));
                }),
        ));
        Some(
            h_flex()
                .id("chat-handoff-bar")
                .ui_container()
                .w_full()
                .h(px(control_height(cx)))
                .px(px(space(SpaceStep::Sm, cx)))
                .items_center()
                .gap(px(space(SpaceStep::Xs, cx)))
                .border_b_1()
                .border_color(cx.theme().border)
                .child(mark(&handoff.provider, cx))
                .child(
                    div()
                        .flex_shrink_0()
                        .type_caption(cx)
                        .text_color(cx.theme().foreground)
                        .child("Handoff to new thread"),
                )
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .type_caption(cx)
                        .text_color(cx.theme().muted_foreground)
                        .child(caption),
                )
                .child(div().flex_1())
                .child(right)
                .into_any_element(),
        )
    }
    pub(super) fn submit_button(
        view: &ChatView,
        window: &mut Window,
        cx: &mut Context<ChatView>,
    ) -> AnyElement {
        let weak: WeakEntity<ChatView> = cx.weak_entity();
        let ready = !view.prompt.read(cx).value().trim().is_empty()
            || !view.attachments.is_empty()
            || !view.thread_refs.is_empty();
        let focus = crate::design::tab_stop(window, cx, "chat-handoff-submit-focus");
        let tip = handoff_tip(view);
        let button = if view.sending.is_some() {
            design::Button::primary("chat-handoff-submit", "New thread")
                .icon(IconName::Plus)
                .tooltip(tip.clone())
                .focus(&focus)
                .loading()
                .into_any_element()
        } else {
            let action = design::Button::primary("chat-handoff-submit", "New thread")
                .icon(IconName::Plus)
                .tooltip(tip.clone())
                .focus(&focus)
                .on_click(move |_, window, cx| {
                    _ = weak.update(cx, |this, cx| this.submit_handoff(window, cx));
                });
            if ready {
                action.into_any_element()
            } else {
                action.disabled(tip.clone()).into_any_element()
            }
        };
        reported(
            "chat-handoff-submit-wrap",
            Facts {
                disabled: !ready || view.sending.is_some(),
                focus: Some(focus),
                hint: Some(tip.into()),
                ..Facts::button("New thread")
            },
            button,
        )
        .into_any_element()
    }
    fn handoff_tip(view: &ChatView) -> String {
        match view.handoff.as_ref() {
            Some(handoff) => format!(
                "Start a new {} thread and send (Enter)",
                handoff.provider_label
            ),
            None => "Start a new thread and send (Enter)".into(),
        }
    }
}
mod ids {
    const PARTS: u32 = 1 << 20;
    pub(in crate::kagan) fn order(row: u64, place: u32, part: u32) -> u64 {
        (row.saturating_mul(2).saturating_add(u64::from(place)))
            .saturating_mul(u64::from(PARTS))
            .saturating_add(u64::from(part.min(PARTS - 1)))
    }
    pub(super) fn named(part: &'static str, id: impl std::fmt::Display) -> gpui::ElementId {
        gpui::ElementId::Name(format!("chat-{part}-{id}").into())
    }
}
mod log {
    use super::part::{Boundary, Fold, Transcript};
    use crate::kagan::chat::view::{Above, ChatView, Pages};
    use gpui::{App, Context};
    use kg_domain::{
        EVENTS_PAGE, EVENTS_PAGE_MAX, Event, EventKind, Op, OpError, OpResult, Order, Role,
        ThreadCommand, ThreadId, ThreadOp, ThreadOption,
    };
    use std::{ops::Range, time::Duration};
    fn turn_split(events: &[Event]) -> usize {
        events
            .iter()
            .position(|event| matches!(event.kind, EventKind::TurnStarted))
            .unwrap_or(events.len())
    }
    fn boundary_prefix(
        events: &[Event],
        fallback: Option<Boundary>,
    ) -> (Vec<Event>, usize, Option<Boundary>) {
        if events
            .first()
            .is_none_or(|event| Boundary::of(event).is_some())
        {
            return (Vec::new(), 0, None);
        }
        let split = turn_split(events);
        let prefix = &events[..split];
        let boundary_rows = Transcript::prefix_rows(prefix);
        let boundary_after = if split < events.len() {
            Boundary::of(&events[split])
        } else {
            fallback
        };
        (prefix.to_vec(), boundary_rows, boundary_after)
    }
    const STREAM_FRAME: Duration = Duration::from_millis(16);
    fn merge_dirty(left: Option<Range<usize>>, right: Range<usize>) -> Range<usize> {
        match left {
            Some(left) => left.start.min(right.start)..left.end.max(right.end),
            None => right,
        }
    }
    struct Page {
        events: Vec<Event>,
        above: Above,
        options: Option<(u64, Vec<ThreadOption>)>,
        commands: Option<(u64, Vec<ThreadCommand>)>,
    }
    impl ChatView {
        pub(super) fn load(&mut self, cx: &mut Context<Self>) {
            let read = read_page(&self.thread, None, cx);
            self.load_task = Some(cx.spawn(async move |this, cx| {
                let read = read.await;
                _ = this.update(cx, |this, cx| {
                    if let Ok(page) = read {
                        this.pages = Pages::Held { above: page.above };
                        let mut events = page.events;
                        let pending = std::mem::take(&mut this.pending);
                        let last = events.last().map_or(0, |event| event.seq);
                        events.extend(pending.into_iter().filter(|event| event.seq > last));
                        this.transcript.fold_from(&events);
                        this.transcript.seed_offered(page.options, page.commands);
                        this.record_history(&events);
                        this.refresh_commands();
                    } else {
                        this.pages = Pages::Unread;
                        let pending = std::mem::take(&mut this.pending);
                        this.transcript.fold_from(&pending);
                        this.record_history(&pending);
                        this.refresh_commands();
                    }
                    this.read_children(cx);
                    this.sync(cx);
                });
            }));
        }
        fn record_history(&mut self, events: &[Event]) {
            self.oldest_seq = events.first().map(|event| event.seq);
            self.oldest_boundary = events.first().and_then(Boundary::of);
            self.turn_starts = events
                .iter()
                .filter(|event| matches!(event.kind, EventKind::TurnStarted))
                .map(|event| event.seq)
                .collect();
            let (boundary_events, boundary_rows, boundary_after) = boundary_prefix(events, None);
            self.boundary_events = boundary_events;
            self.boundary_rows = boundary_rows;
            self.boundary_after = boundary_after;
        }
        pub(super) fn older_page(&mut self, cx: &mut Context<Self>) {
            let Some(first) = self.oldest_seq else {
                return;
            };
            if !self.older_waits() || self.older_task.is_some() {
                return;
            }
            let read = read_page(&self.thread, Some(first), cx);
            self.older_task = Some(cx.spawn(async move |this, cx| {
                let read = read.await;
                _ = this.update(cx, |this, cx| {
                    this.older_task = None;
                    let Ok(page) = read else {
                        this.pages = Pages::Held {
                            above: Above::Failed,
                        };
                        cx.notify();
                        return;
                    };
                    if page.events.is_empty() {
                        this.pages = Pages::Held { above: Above::End };
                        return;
                    }
                    this.pages = Pages::Held { above: page.above };
                    this.turn_starts.extend(
                        page.events
                            .iter()
                            .filter(|event| matches!(event.kind, EventKind::TurnStarted))
                            .map(|event| event.seq),
                    );
                    let anchor = this.scroller.read(cx).logical_scroll_top();
                    let held = this.transcript.rows.get(anchor.item_ix).map(|row| row.id);
                    if this.boundary_events.is_empty() {
                        this.prepend_page(&page.events, held, anchor, cx);
                    } else {
                        this.replace_boundary_page(page.events, held, anchor, cx);
                    }
                });
            }));
        }
        fn prepend_page(
            &mut self,
            events: &[Event],
            held: Option<u64>,
            anchor: gpui::ListOffset,
            cx: &mut Context<Self>,
        ) {
            let old_boundary = self.oldest_boundary;
            let added = self.transcript.prepend_older(events, old_boundary);
            self.oldest_seq = events.first().map(|event| event.seq);
            self.oldest_boundary = events.first().and_then(Boundary::of);
            let (boundary_events, boundary_rows, boundary_after) =
                boundary_prefix(events, old_boundary);
            self.boundary_events = boundary_events;
            self.boundary_rows = boundary_rows;
            self.boundary_after = boundary_after;
            self.splice_scroller(0..0, added, held, anchor, cx);
            self.sync(cx);
        }
        fn replace_boundary_page(
            &mut self,
            events: Vec<Event>,
            held: Option<u64>,
            anchor: gpui::ListOffset,
            cx: &mut Context<Self>,
        ) {
            let old_boundary_rows = self.boundary_rows;
            let old_boundary_after = self.boundary_after;
            let mut combined = events;
            combined.append(&mut self.boundary_events);
            self.oldest_seq = combined.first().map(|event| event.seq);
            self.oldest_boundary = combined.first().and_then(Boundary::of);
            let (boundary_events, boundary_rows, boundary_after) =
                boundary_prefix(&combined, old_boundary_after);
            self.boundary_events = boundary_events;
            self.boundary_rows = boundary_rows;
            self.boundary_after = boundary_after;
            let (removed, added) =
                self.transcript
                    .replace_older(old_boundary_rows, &combined, old_boundary_after);
            self.splice_scroller(0..removed, added, held, anchor, cx);
            self.sync(cx);
        }
        fn splice_scroller(
            &mut self,
            old: Range<usize>,
            added: usize,
            held: Option<u64>,
            anchor: gpui::ListOffset,
            cx: &mut Context<Self>,
        ) {
            if old.end == 0 && added == 0 {
                return;
            }
            let at = held.map(|id| {
                self.transcript
                    .rows
                    .partition_point(|row| row.id <= id)
                    .saturating_sub(1)
            });
            self.frame.scroller_quiet = true;
            self.scroller.update(cx, |state, cx| {
                state.splice(old, added, cx);
                if let Some(at) = at {
                    state.scroll_to_offset(
                        gpui::ListOffset {
                            item_ix: at,
                            offset_in_item: anchor.offset_in_item,
                        },
                        cx,
                    );
                }
            });
        }
        pub(super) fn older_waits(&self) -> bool {
            matches!(
                self.pages,
                Pages::Held {
                    above: Above::More | Above::Failed
                }
            )
        }
        pub(super) fn page_problem(&self) -> Option<&'static str> {
            match self.pages {
                Pages::Unread => {
                    Some("Could not read this chat's log. Open the thread again to try.")
                }
                Pages::Held {
                    above: Above::Failed,
                } => Some("Could not load older events. Scroll up to try again."),
                Pages::Waiting
                | Pages::Held {
                    above: Above::More | Above::End,
                } => None,
            }
        }
        pub(super) fn older_at_top(&mut self, cx: &mut Context<Self>) {
            if self.older_task.is_some() || !self.older_waits() {
                return;
            }
            if self.scroller.read(cx).logical_scroll_top().item_ix > 0 {
                return;
            }
            self.older_page(cx);
        }
        fn is_stream(event: &Event) -> bool {
            matches!(
                &event.kind,
                EventKind::Message {
                    role: Role::Agent,
                    ..
                } | EventKind::Thought { .. }
            )
        }
        fn schedule_stream(&mut self, cx: &mut Context<Self>) {
            if self.stream_task.is_some() {
                return;
            }
            self.stream_task = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(STREAM_FRAME).await;
                _ = this.update(cx, ChatView::flush_stream);
            }));
        }
        fn flush_stream(&mut self, cx: &mut Context<Self>) {
            let Some(dirty) = self.drain_stream(cx) else {
                return;
            };
            let dirty = match self.transcript.flush_messages() {
                Some(range) => merge_dirty(Some(dirty), range),
                None => dirty,
            };
            self.finish_fold(Some(dirty), cx);
        }
        fn drain_stream(&mut self, cx: &mut Context<Self>) -> Option<Range<usize>> {
            self.stream_task = None;
            let events = std::mem::take(&mut self.stream);
            let mut dirty = None;
            for event in &events {
                if let Some(range) = self.apply_event(event, cx) {
                    dirty = Some(merge_dirty(dirty, range));
                }
            }
            dirty
        }
        fn apply_event(&mut self, event: &Event, cx: &mut Context<Self>) -> Option<Range<usize>> {
            if self.oldest_seq.is_none() {
                self.oldest_seq = Some(event.seq);
            }
            if self.oldest_boundary.is_none() {
                self.oldest_boundary = Boundary::of(event);
            }
            if matches!(event.kind, EventKind::TurnStarted) {
                self.turn_starts.push(event.seq);
            }
            let now = cx.background_executor().now();
            let dirty = match self.transcript.absorb_live(event, now) {
                Fold::Dirty(range) => Some(range),
                Fold::Ignored => None,
            };
            if matches!(event.kind, EventKind::Commands { .. }) {
                self.refresh_commands();
            }
            dirty
        }
        fn finish_fold(&mut self, dirty: Option<Range<usize>>, cx: &mut Context<Self>) {
            self.sync(cx);
            let Some(range) = dirty else {
                return;
            };
            let count = self.scroller.read(cx).item_count();
            let start = range.start.min(count);
            let end = range.end.min(count);
            if start >= end {
                return;
            }
            let quiet = self.frame.scroller_quiet;
            self.frame.scroller_quiet = true;
            if !self
                .scroller
                .update(cx, |state, cx| state.remeasure_items(start..end, cx))
            {
                self.frame.scroller_quiet = quiet;
            }
        }
        pub(super) fn absorb(&mut self, event: &Event, cx: &mut Context<Self>) {
            if event.thread_id == self.thread && matches!(event.kind, EventKind::Rewound { .. }) {
                self.pending.clear();
                self.stream.clear();
                self.stream_task = None;
                self.boundary_events.clear();
                self.boundary_rows = 0;
                self.boundary_after = None;
                self.oldest_seq = None;
                self.oldest_boundary = None;
                self.turn_starts.clear();
                self.pages = Pages::Waiting;
                self.older_task = None;
                self.transcript.fold_from(&[]);
                self.transcript.options.clear();
                self.transcript.options_seq = None;
                self.transcript.commands.clear();
                self.transcript.commands_seq = None;
                self.load(cx);
                self.sync(cx);
                return;
            }
            if self.pages == Pages::Waiting {
                self.pending.push(event.clone());
                return;
            }
            if Self::is_stream(event) {
                self.stream.push(event.clone());
                self.schedule_stream(cx);
                return;
            }
            let mut dirty = self.drain_stream(cx);
            if let Some(range) = self.apply_event(event, cx) {
                dirty = Some(merge_dirty(dirty, range));
            }
            if let Some(range) = self.transcript.flush_messages() {
                dirty = Some(merge_dirty(dirty, range));
            }
            self.finish_fold(dirty, cx);
        }
    }
    #[derive(Clone, Copy)]
    struct Log {
        after: Option<u64>,
        before: Option<u64>,
        limit: u32,
        order: Order,
        kind: Option<&'static str>,
    }
    fn read_page(
        thread: &ThreadId,
        before: Option<u64>,
        cx: &mut App,
    ) -> gpui::Task<Result<Page, OpError>> {
        let newest = read_log(
            thread,
            Log {
                after: None,
                before,
                limit: EVENTS_PAGE,
                order: Order::Desc,
                kind: None,
            },
            cx,
        );
        let offered = before.is_none().then(|| {
            (
                read_offered(thread, "options", cx),
                read_offered(thread, "commands", cx),
            )
        });
        let id = thread.clone();
        cx.spawn(async move |cx| {
            let newest = events_of(newest.await)?;
            let (options, commands) = match offered {
                Some((options_read, commands_read)) => (
                    latest_options(events_of(options_read.await)?),
                    latest_commands(events_of(commands_read.await)?),
                ),
                None => (None, None),
            };
            let older = newest.len() == EVENTS_PAGE as usize;
            let above = if older { Above::More } else { Above::End };
            let Some(oldest) = newest
                .last()
                .map(|event| (event.seq, event.kind == EventKind::TurnStarted))
            else {
                return Ok(Page {
                    events: Vec::new(),
                    above,
                    options,
                    commands,
                });
            };
            let (oldest_seq, starts_turn) = oldest;
            let mut events: Vec<Event> = newest.into_iter().rev().collect();
            if starts_turn {
                return Ok(Page {
                    events,
                    above,
                    options,
                    commands,
                });
            }
            let Some(start) = cx.update(|cx| turn_start(&id, oldest_seq, cx)).await? else {
                return Ok(Page {
                    events,
                    above,
                    options,
                    commands,
                });
            };
            let gap = cx.update(|cx| {
                read_log(
                    &id,
                    Log {
                        after: Some(start.saturating_sub(1)),
                        before: Some(oldest_seq),
                        limit: EVENTS_PAGE_MAX,
                        order: Order::Asc,
                        kind: None,
                    },
                    cx,
                )
            });
            let mut gap = events_of(gap.await)?;
            if u64::try_from(gap.len()).is_ok_and(|len| len == oldest_seq.saturating_sub(start)) {
                gap.append(&mut events);
                events = gap;
            }
            Ok(Page {
                events,
                above,
                options,
                commands,
            })
        })
    }
    fn read_offered(
        thread: &ThreadId,
        kind: &'static str,
        cx: &mut App,
    ) -> gpui::Task<Result<OpResult, OpError>> {
        read_log(
            thread,
            Log {
                after: None,
                before: None,
                limit: 1,
                order: Order::Desc,
                kind: Some(kind),
            },
            cx,
        )
    }
    fn latest_options(events: Vec<Event>) -> Option<(u64, Vec<ThreadOption>)> {
        events.into_iter().find_map(|event| match event.kind {
            EventKind::Options { options } => Some((event.seq, options)),
            _ => None,
        })
    }
    fn latest_commands(events: Vec<Event>) -> Option<(u64, Vec<ThreadCommand>)> {
        events.into_iter().find_map(|event| match event.kind {
            EventKind::Commands { commands } => Some((event.seq, commands)),
            _ => None,
        })
    }
    fn turn_start(
        thread: &ThreadId,
        before: u64,
        cx: &mut App,
    ) -> gpui::Task<Result<Option<u64>, OpError>> {
        let read = read_log(
            thread,
            Log {
                after: None,
                before: Some(before),
                limit: 1,
                order: Order::Desc,
                kind: Some("turn.started"),
            },
            cx,
        );
        cx.spawn(async move |_| Ok(events_of(read.await)?.first().map(|event| event.seq)))
    }
    fn read_log(
        thread: &ThreadId,
        log: Log,
        cx: &mut App,
    ) -> gpui::Task<Result<OpResult, OpError>> {
        crate::kagan::dispatch::send(
            Op::Thread(ThreadOp::Events {
                id: thread.clone(),
                after_seq: log.after,
                before_seq: log.before,
                limit: Some(log.limit),
                order: Some(log.order),
                kind: log.kind.map(str::to_owned),
                all: false,
            }),
            cx,
        )
    }
    fn events_of(result: Result<OpResult, OpError>) -> Result<Vec<Event>, OpError> {
        match result? {
            OpResult::Events(events) => Ok(events),
            _ => Err(OpError::Failed(
                "an events read answered another result".into(),
            )),
        }
    }
}
mod message {
    mod chips {
        use crate::design::geometry::chat::FILE_CHIP_MAX;
        use crate::design::{SpaceStep, space};
        use crate::kagan::chat::part::model::Staged;
        use crate::kagan::chat::view::{ChatRequest, ChatView};
        use crate::theme::TypeScale as _;
        use crate::ui_observe::UiObserveExt as _;
        use crate::ui_registry::Facts;
        use gpui::{
            AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
            SharedString, StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, div,
            px,
        };
        use kg_domain::{Attachment, MentionOf, ThreadId};
        use kg_kit::component::ActiveTheme as _;
        use kg_kit::component::tooltip::Tooltip;
        use kg_kit::component::{Icon, Sizable as _, h_flex};
        use kg_kit::icons::IconName;
        use std::rc::Rc;
        pub(in crate::kagan::chat) fn file_chips(
            id: u64,
            bare: &[ThreadId],
            staged: &[Staged],
            chat: &WeakEntity<ChatView>,
            window: &mut Window,
            cx: &mut App,
        ) -> Option<AnyElement> {
            let attachments = || staged.iter().map(|item| &item.attachment);
            let mut seen: Vec<ThreadId> = Vec::new();
            let mut refs: Vec<(ThreadId, String)> = Vec::new();
            for attachment in attachments() {
                if let Attachment::Mention {
                    of: MentionOf::Thread,
                    name,
                    uri,
                } = attachment
                    && let Some(thread) = uri.strip_prefix("kg://thread/")
                {
                    let tid = ThreadId(thread.to_owned());
                    if !seen.contains(&tid) {
                        seen.push(tid.clone());
                        refs.push((tid, name.clone()));
                    }
                }
            }
            for tid in bare {
                if !seen.contains(tid) && crate::kagan::chat::refs::resolve(tid, cx).is_some() {
                    seen.push(tid.clone());
                    refs.push((tid.clone(), String::new()));
                }
            }
            let mut files: Vec<AnyElement> = attachments()
                .enumerate()
                .filter_map(|(index, attachment)| match attachment {
                    Attachment::File { name, uri, .. } if uri.starts_with("file://") => {
                        Some(chip(index, id, name, "File", IconName::FileText, cx))
                    }
                    Attachment::Mention { of, name, .. } => {
                        if *of == MentionOf::Thread {
                            return None;
                        }
                        let (kind, icon) = match of {
                            MentionOf::Folder => ("Folder", IconName::Folder),
                            MentionOf::Thread => ("Thread", IconName::MessagesSquare),
                            MentionOf::Project => ("Project", IconName::Boxes),
                        };
                        Some(chip(index, id, name, kind, icon, cx))
                    }
                    Attachment::Image { .. } | Attachment::File { .. } => None,
                })
                .collect();
            for (offset, (tid, fallback)) in refs.iter().enumerate() {
                files.push(thread_pill(id, offset, tid, fallback, chat, window, cx));
            }
            (!files.is_empty()).then(|| {
                h_flex()
                    .gap(px(space(SpaceStep::Xs, cx)))
                    .flex_wrap()
                    .min_w_0()
                    .children(files)
                    .into_any_element()
            })
        }
        fn thread_chip_style(
            chip: gpui::Stateful<gpui::Div>,
            cx: &App,
        ) -> gpui::Stateful<gpui::Div> {
            chip.h(px(crate::theme::control_height(cx)))
                .px(px(space(SpaceStep::Sm, cx)))
                .gap(px(space(SpaceStep::Xs, cx)))
                .rounded(px(crate::theme::radius(cx)))
                .bg(cx.theme().background)
        }
        fn thread_chip_contents(name: SharedString, cx: &App) -> [AnyElement; 2] {
            let muted = cx.theme().muted_foreground;
            [
                Icon::new(IconName::MessagesSquare)
                    .xsmall()
                    .text_color(muted)
                    .into_any_element(),
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .type_caption(cx)
                    .child(name)
                    .into_any_element(),
            ]
        }
        fn thread_pill(
            msg: u64,
            index: usize,
            tid: &ThreadId,
            fallback: &str,
            chat: &WeakEntity<ChatView>,
            window: &mut Window,
            cx: &mut App,
        ) -> AnyElement {
            let record = crate::kagan::chat::refs::resolve(tid, cx);
            let Some((title, archived)) = record else {
                let name = if fallback.is_empty() {
                    tid.0.clone()
                } else {
                    fallback.to_owned()
                };
                return thread_chip_style(
                    div()
                        .id(ElementId::Name(
                            format!("chat-thread-ref-{msg}-{index}").into(),
                        ))
                        .flex()
                        .items_center(),
                    cx,
                )
                .min_w_0()
                .max_w(px(FILE_CHIP_MAX))
                .text_color(cx.theme().muted_foreground)
                .tooltip(move |window, cx| {
                    Tooltip::new("Thread deleted".to_owned()).build(window, cx)
                })
                .ui_observe_as(Facts::label("Deleted thread".to_owned(), name.clone()))
                .children(thread_chip_contents(name.into(), cx))
                .into_any_element();
            };
            let tip = if archived {
                format!("{title} (archived) · Open thread")
            } else {
                format!("{title} · Open thread")
            };
            let focus =
                crate::design::tab_stop(window, cx, format!("chat-thread-ref-{msg}-{index}-focus"));
            let go: Rc<dyn Fn(&mut App)> = {
                let (chat, target) = (chat.clone(), tid.clone());
                Rc::new(move |cx| {
                    _ = chat.update(cx, |_, cx| cx.emit(ChatRequest::Select(target.clone())));
                })
            };
            let key_go = go.clone();
            let open = move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut App| go(cx);
            let key_open = move |event: &gpui::KeyDownEvent, _: &mut Window, cx: &mut App| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    key_go(cx);
                    cx.stop_propagation();
                }
            };
            let label = format!("Thread {title}");
            let chip = thread_chip_style(
                crate::kagan::chat::chip::interactive_chip(
                    ElementId::Name(format!("chat-thread-ref-{msg}-{index}-chip").into()),
                    &focus,
                    cx,
                ),
                cx,
            )
            .hover(|row| row.bg(cx.theme().list_hover))
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            .on_click(open)
            .on_key_down(key_open)
            .children(thread_chip_contents(title.into(), cx));
            crate::kagan::controls::control(
                ElementId::Name(format!("chat-thread-ref-{msg}-{index}").into()),
                Facts {
                    focus: Some(focus),
                    hint: Some("Open thread".into()),
                    ..Facts::button(label)
                },
                chip,
            )
            .into_any_element()
        }
        pub(super) fn chip(
            index: usize,
            id: u64,
            name: &str,
            kind: &str,
            icon: IconName,
            cx: &App,
        ) -> AnyElement {
            let muted = cx.theme().muted_foreground;
            let tip = name.to_owned();
            let label = format!("{kind} {name}");
            div()
                .id(ElementId::Name(format!("chat-file-{id}-{index}").into()))
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .ui_observe_as(Facts::label(label, name.to_owned()))
                .flex()
                .items_center()
                .gap(px(space(SpaceStep::Xs, cx)))
                .min_w_0()
                .max_w(px(FILE_CHIP_MAX))
                .px(px(space(SpaceStep::Sm, cx)))
                .h(px(crate::theme::control_height(cx)))
                .rounded(px(crate::theme::radius(cx)))
                .bg(cx.theme().background)
                .child(Icon::new(icon).xsmall().text_color(muted))
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .type_caption(cx)
                        .child(name.to_owned()),
                )
                .into_any_element()
        }
    }
    mod menu {
        use crate::design::{SpaceStep, space};
        use crate::kagan::actions::{ContinueInNewThread, EditMessage};
        use crate::kagan::chat::view::ChatView;
        use crate::kagan::controls::{MenuKey, bound_strokes, menu_item_with_keys};
        use gpui::{App, ClipboardItem, SharedString, WeakEntity, Window};
        use kg_domain::Role;
        use kg_kit::component::menu::{PopupMenu, PopupMenuItem};
        #[derive(Clone)]
        pub(in crate::kagan::chat) struct Menu {
            pub(super) chat: WeakEntity<ChatView>,
            pub(super) seq: u64,
            pub(super) text: SharedString,
            pub(super) edit: bool,
            pub(super) cont: bool,
        }
        impl Menu {
            pub(in crate::kagan::chat) fn of(
                this: &ChatView,
                chat: &WeakEntity<ChatView>,
                seq: u64,
                role: Role,
                text: SharedString,
                cx: &App,
            ) -> Self {
                Self {
                    chat: chat.clone(),
                    seq,
                    text,
                    edit: this.can_edit(seq, role, cx),
                    cont: role == Role::Agent && this.can_continue_here(seq, cx),
                }
            }
            pub(in crate::kagan::chat) fn none(
                chat: WeakEntity<ChatView>,
                seq: u64,
                text: SharedString,
            ) -> Self {
                Self {
                    chat,
                    seq,
                    text,
                    edit: false,
                    cont: false,
                }
            }
            pub(super) fn build(
                self,
                menu: PopupMenu,
                _window: &mut Window,
                cx: &mut App,
            ) -> PopupMenu {
                let height = crate::theme::row_height(cx);
                let gap = space(SpaceStep::Lg, cx);
                let copy_id = format!("chat-message-{}-copy", self.seq);
                let copy_key = MenuKey::new(&[], cx);
                let copied = self.text.clone();
                let menu = menu.item(
                    PopupMenuItem::element(move |_, _| {
                        menu_item_with_keys(
                            copy_id.clone(),
                            "Copy",
                            copy_key.clone(),
                            height,
                            gap,
                            None,
                        )
                    })
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(copied.to_string()));
                    }),
                );
                let menu = if self.edit {
                    let id = format!("chat-message-{}-edit", self.seq);
                    let chat = self.chat.clone();
                    let seq = self.seq;
                    let key = MenuKey::new(&bound_strokes(&EditMessage, cx), cx);
                    menu.item(
                        PopupMenuItem::element(move |_, _| {
                            menu_item_with_keys(
                                id.clone(),
                                "Edit and rerun…",
                                key.clone(),
                                height,
                                gap,
                                None,
                            )
                        })
                        .on_click(move |_, window, cx| {
                            _ = chat.update(cx, |this, cx| this.start_sent_here(seq, window, cx));
                        }),
                    )
                } else {
                    menu
                };
                if self.cont {
                    let id = format!("chat-message-{}-continue", self.seq);
                    let chat = self.chat.clone();
                    let seq = self.seq;
                    let key = MenuKey::new(&bound_strokes(&ContinueInNewThread, cx), cx);
                    menu.item(
                        PopupMenuItem::element(move |_, _| {
                            menu_item_with_keys(
                                id.clone(),
                                "Continue in a new thread",
                                key.clone(),
                                height,
                                gap,
                                None,
                            )
                        })
                        .on_click(move |_, window, cx| {
                            _ = chat.update(cx, |this, cx| this.continue_from(seq, window, cx));
                        }),
                    )
                } else {
                    menu
                }
            }
        }
    }
    use super::composer;
    use crate::design::{IconButton, SpaceStep, prose, space};
    use crate::kagan::chat::ids;
    use crate::kagan::chat::part::model::Staged;
    use crate::kagan::chat::view::ChatView;
    use crate::kagan::controls::control;
    use crate::theme::{FOCUS_WIDTH, TypeScale as _, quiet_ink};
    use crate::ui_observe::UiObserveExt as _;
    use crate::ui_registry::Facts;
    pub(super) use chips::file_chips;
    use gpui::prelude::FluentBuilder as _;
    use gpui::{
        AnyElement, App, ClipboardItem, FocusHandle, InteractiveElement as _, IntoElement,
        ParentElement as _, SharedString, Styled as _, WeakEntity, Window, div, px, relative,
    };
    use kg_domain::{Attachment, Role, ThreadId};
    use kg_kit::base::SelectableText;
    use kg_kit::component::ActiveTheme as _;
    use kg_kit::component::menu::ContextMenuExt as _;
    use kg_kit::component::{h_flex, v_flex};
    pub(super) use menu::Menu;
    #[derive(Clone, Copy)]
    pub(super) struct Said<'a> {
        pub(super) id: u64,
        pub(super) role: Role,
        pub(super) text: &'a SharedString,
        pub(super) refs: &'a [ThreadId],
        pub(super) staged: &'a [Staged],
        pub(super) clock: &'a SharedString,
        pub(super) who: &'a str,
        pub(super) thread: &'a ThreadId,
        pub(super) ending: prose::Ending,
        pub(super) chat: &'a WeakEntity<ChatView>,
    }
    pub(super) fn message_view(
        said: Said<'_>,
        menu: Menu,
        focus: FocusHandle,
        available: Option<f32>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let Said {
            id,
            role,
            text,
            refs,
            staged,
            clock,
            who,
            ending,
            ..
        } = said;
        let user = role == Role::User;
        let element = ids::named("message", id);
        let focused = focus.is_focused(window);
        let copied = text.clone();
        let wording = words(said, available, cx);
        let files = file_chips(id, refs, staged, said.chat, window, cx);
        let cards: Vec<&Staged> = staged
            .iter()
            .filter(|item| match &item.attachment {
                Attachment::Image { .. } => true,
                Attachment::File { uri, .. } => !uri.starts_with("file://"),
                Attachment::Mention { .. } => false,
            })
            .collect();
        let cards = super::attach::sent(&cards, cx);
        let hover = Hover {
            clock: clock.clone(),
            text: text.clone(),
            place: Chip::of(available, ending),
            user,
            focused,
            menu: menu.clone(),
        };
        let body = if user {
            bubble(id, cards, wording, files, hover, available, cx)
        } else {
            let hover = hover_actions(id, hover, cx);
            v_flex()
                .gap(px(space(SpaceStep::Xs, cx)))
                .children(cards)
                .when_some(wording, gpui::ParentElement::child)
                .children(files)
                .child(hover)
                .when(ending == prose::Ending::Block, |column| {
                    column.pb(px(
                        crate::theme::control_height(cx) + space(SpaceStep::Xs, cx)
                    ))
                })
                .into_any_element()
        };
        div()
            .id(element)
            .relative()
            .group("chat-message")
            .track_focus(&focus)
            .tab_stop(true)
            .on_key_down(move |event: &gpui::KeyDownEvent, _, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    cx.write_to_clipboard(ClipboardItem::new_string(copied.to_string()));
                }
            })
            .ui_observe_as(Facts {
                focus: Some(focus),
                ..Facts::label(format!("{who}, {clock}"), text.clone())
            })
            .child(body)
            .when(focused && !user, |message| {
                message.child(ring(crate::theme::radius(cx), cx))
            })
            .context_menu(move |popup, window, cx| menu.clone().build(popup, window, cx))
            .into_any_element()
    }
    fn words(said: Said<'_>, available: Option<f32>, cx: &mut App) -> Option<AnyElement> {
        let Said {
            id,
            role,
            text,
            thread,
            chat,
            ..
        } = said;
        if text.trim().is_empty() {
            return None;
        }
        let user = role == Role::User;
        let (width, blocks) = match available.map(|width| width.min(composer::COLUMN)) {
            Some(width) if !user => (prose::MEASURE.min(width), prose::Blocks::Column(width)),
            _ => (prose::MEASURE, prose::Blocks::Box),
        };
        Some(
            div()
                .id(ids::named("message-words", id))
                .relative()
                .w_full()
                .min_w_0()
                .when(!user, |words| words.max_w(px(width)))
                .type_body(cx)
                .line_height(relative(prose::LINE_HEIGHT))
                .text_color(cx.theme().foreground)
                .child(words_view(id, text, thread, chat, blocks, cx))
                .ui_container()
                .into_any_element(),
        )
    }
    fn words_view(
        id: u64,
        text: &SharedString,
        thread: &ThreadId,
        chat: &WeakEntity<ChatView>,
        blocks: prose::Blocks,
        cx: &App,
    ) -> AnyElement {
        let view = prose::view(
            format!("chat-message-md-{id}"),
            text.clone(),
            ids::order(id, 0, 0),
            blocks,
            cx,
        );
        #[cfg(feature = "desktop")]
        {
            let view = crate::kagan::browser::links::chat_links(view, chat);
            let column = match blocks {
                prose::Blocks::Box => return view.into_any_element(),
                prose::Blocks::Column(width) => width,
            };
            let prototype_thread = thread.clone();
            view.markdown_block_parser(move |node, parse| {
                super::prototype::claim(node, parse, &prototype_thread, id)
            })
            .markdown_block_renderer(super::prototype::NAME, move |node, window, cx| {
                div()
                    .w(px(column))
                    .child(super::prototype::draw(node, window, cx))
            })
            .into_any_element()
        }
        #[cfg(not(feature = "desktop"))]
        {
            let _ = (id, thread, chat);
            view.into_any_element()
        }
    }
    fn ring(radius: f32, cx: &App) -> AnyElement {
        let gap = space(SpaceStep::Sm, cx);
        div()
            .absolute()
            .inset(px(-gap))
            .border(px(FOCUS_WIDTH))
            .border_color(cx.theme().ring)
            .rounded(px(radius + gap))
            .into_any_element()
    }
    fn bubble(
        id: u64,
        cards: Option<AnyElement>,
        wording: Option<AnyElement>,
        files: Option<AnyElement>,
        hover: Hover,
        available: Option<f32>,
        cx: &mut App,
    ) -> AnyElement {
        let place = hover.place;
        let focused = hover.focused;
        let hover = hover_actions(id, hover, cx);
        let radius = crate::theme::radius(cx);
        let bubble = div()
            .id(ids::named("message-bubble", id))
            .relative()
            .bg(cx.theme().secondary)
            .rounded(px(radius))
            .px(px(space(SpaceStep::Md, cx)))
            .py(px(space(SpaceStep::Sm, cx)))
            .child(
                v_flex()
                    .gap(px(space(SpaceStep::Sm, cx)))
                    .items_start()
                    .children(cards)
                    .when_some(wording, gpui::ParentElement::child)
                    .children(files),
            )
            .ui_container();
        let max = px(available.map_or(composer::COLUMN, |width| width.min(composer::COLUMN)) * 0.8);
        let body = match place {
            Chip::Margin => h_flex()
                .relative()
                .items_end()
                .child(hover)
                .child(div().max_w(max).child(bubble))
                .when(focused, |row| row.child(ring(radius, cx))),
            Chip::Overlay => div()
                .relative()
                .max_w(max)
                .child(bubble)
                .child(hover)
                .when(focused, |row| row.child(ring(radius, cx))),
        };
        v_flex().items_end().child(body).into_any_element()
    }
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Chip {
        Margin,
        Overlay,
    }
    impl Chip {
        fn of(available: Option<f32>, ending: prose::Ending) -> Self {
            match available {
                Some(width)
                    if width + 2. * crate::design::geometry::chat::TRANSCRIPT_ROW_INSET
                        >= composer::COLUMN
                        && ending == prose::Ending::Words =>
                {
                    Self::Margin
                }
                _ => Self::Overlay,
            }
        }
    }
    struct Hover {
        clock: SharedString,
        text: SharedString,
        place: Chip,
        user: bool,
        focused: bool,
        menu: Menu,
    }
    fn hover_actions(id: u64, hover: Hover, cx: &mut App) -> AnyElement {
        let Hover {
            clock,
            text,
            place,
            user,
            focused,
            menu,
        } = hover;
        let surface = if user {
            cx.theme().secondary
        } else {
            cx.theme().background
        };
        let gap = px(space(SpaceStep::Sm, cx));
        let mut chip = h_flex()
            .id(format!("chat-message-chip-{id}"))
            .gap(gap)
            .items_center()
            .rounded(px(crate::theme::radius(cx)));
        chip = match (place, user) {
            (Chip::Margin, true) => chip.pr(gap),
            (Chip::Margin, false) => chip.absolute().bottom_0().right_0(),
            (Chip::Overlay, _) => chip.absolute().bottom_0().right_0().pl(gap).bg(surface),
        };
        if place == Chip::Overlay {
            chip = chip.child(fade(id, surface, cx));
        }
        let edit_button = menu.edit.then(|| {
            let chat = menu.chat.clone();
            let seq = menu.seq;
            control(
                format!("chat-edit-{id}"),
                Facts::button("Edit and rerun"),
                IconButton::new(
                    format!("chat-edit-{id}-button"),
                    kg_kit::icons::IconName::Pencil,
                    "Edit and rerun",
                )
                .tooltip("Edit and rerun…")
                .skip_tab()
                .on_click(move |_, window, cx| {
                    _ = chat.update(cx, |this, cx| this.start_sent_here(seq, window, cx));
                }),
            )
        });
        let fork_button = menu.cont.then(|| {
            let chat = menu.chat.clone();
            let seq = menu.seq;
            control(
                format!("chat-fork-{id}"),
                Facts::button("Continue in a new thread"),
                IconButton::new(
                    format!("chat-fork-{id}-button"),
                    kg_kit::icons::IconName::GitBranch,
                    "Continue in a new thread",
                )
                .tooltip("Continue in a new thread")
                .skip_tab()
                .on_click(move |_, window, cx| {
                    _ = chat.update(cx, |this, cx| this.continue_from(seq, window, cx));
                }),
            )
        });
        chip.when(!focused, gpui::Styled::invisible)
            .group_hover("chat-message", gpui::Styled::visible)
            .child(
                div()
                    .type_caption(cx)
                    .text_color(cx.theme().muted_foreground)
                    .child(clock),
            )
            .children(edit_button)
            .children(fork_button)
            .child(control(
                format!("chat-copy-{id}"),
                Facts::button("Copy"),
                IconButton::new(
                    format!("chat-copy-{id}-button"),
                    kg_kit::icons::IconName::Copy,
                    "Copy",
                )
                .tooltip("Copy the message")
                .skip_tab()
                .on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
                }),
            ))
            .ui_container()
            .into_any_element()
    }
    fn fade(id: u64, surface: gpui::Hsla, cx: &App) -> AnyElement {
        let width = px(space(SpaceStep::Lg, cx));
        div()
            .id(format!("chat-copy-fade-{id}"))
            .ui_container()
            .absolute()
            .left(px(-space(SpaceStep::Lg, cx)))
            .top_0()
            .bottom_0()
            .w(width)
            .bg(gpui::linear_gradient(
                90.,
                gpui::linear_color_stop(surface.opacity(0.), 0.),
                gpui::linear_color_stop(surface, 1.),
            ))
            .into_any_element()
    }
    pub(super) fn notice_view(id: u64, text: &str, cx: &mut App) -> AnyElement {
        div()
            .id(ids::named("notice", id))
            .ui_observe_as(Facts::label(text.to_owned(), text.to_owned()))
            .type_caption(cx)
            .text_color(quiet_ink(cx))
            .child(
                SelectableText::new(
                    gpui::ElementId::Name(format!("chat-notice-text-{id}").into()),
                    text.to_owned(),
                )
                .document_order(ids::order(id, 0, 0)),
            )
            .into_any_element()
    }
}
mod mode {
    use crate::design::choice::ChoiceExt as _;
    use crate::design::popover::PopoverTrigger;
    use crate::design::{
        self, SpaceStep, control_height, geometry::composer as geo, radius, space,
    };
    use crate::kagan::actions::CHAT_MENU;
    use crate::kagan::chat::chip::interactive_chip;
    use crate::kagan::chat::composer::state::Shown;
    use crate::kagan::chat::mode_switch::{PendingModeSwitch, QueuedModeSwitch, choose_mode};
    use crate::kagan::chat::thread_option::{Ends, current, describe, icon, switch, value_line};
    use crate::kagan::chat::view::{ActivePopover, ChatView, ComposerMenu, PickComposerRow};
    use crate::kagan::controls::reported;
    use crate::theme::TypeScale as _;
    use crate::ui_observe::UiObserveExt as _;
    use crate::ui_registry::Facts;
    use gpui::prelude::FluentBuilder as _;
    use gpui::{
        Anchor, AnyElement, App, ClickEvent, Context, ElementId, FocusHandle,
        InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Role, ScrollHandle,
        SharedString, StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, div, px,
    };
    use kg_domain::{ModeRisk, ThreadOption, ThreadOptionValue, is_approve_all_mode};
    use kg_kit::component::ActiveTheme as _;
    use kg_kit::component::popover::Popover;
    use kg_kit::component::scroll::ScrollableElement as _;
    use kg_kit::component::tooltip::Tooltip;
    use kg_kit::component::{Icon, Sizable as _, h_flex};
    use kg_kit::icons::IconName;
    pub(super) fn controls(
        view: &ChatView,
        shown: &Shown,
        window: &mut Window,
        cx: &mut Context<ChatView>,
    ) -> Vec<AnyElement> {
        if shown.archived {
            return Vec::new();
        }
        let offered: Vec<&ThreadOption> = view
            .transcript
            .options
            .iter()
            .filter(|option| option.current().is_some())
            .collect();
        let mut controls: Vec<AnyElement> = Vec::new();
        if shown.chip() {
            controls.extend(
                offered
                    .iter()
                    .filter(|option| option.is_mode())
                    .map(|option| {
                        let open = matches!(
                            &view.popover,
                            Some(ActivePopover::Composer(menu)) if menu.is_mode(&option.id)
                        );
                        let queued = view
                            .queued_mode_switch
                            .as_ref()
                            .filter(|queued| queued.option == option.id);
                        value_chip(option, &current(option), queued, open, window, cx)
                    }),
            );
        }
        let rest: Vec<&ThreadOption> = offered
            .iter()
            .copied()
            .filter(|option| !option.is_mode())
            .collect();
        if !rest.is_empty() || view.handoff.is_some() || (!shown.chip() && offered.is_empty()) {
            let menu = match &view.popover {
                Some(ActivePopover::Option(m)) => Some(m),
                _ => None,
            };
            controls.push(super::option_menu::model_chip(
                view, &rest, menu, window, cx,
            ));
        }
        controls
    }
    fn mode_chip(chip: gpui::Stateful<gpui::Div>, cx: &App) -> gpui::Stateful<gpui::Div> {
        chip.h(px(control_height(cx)))
            .min_w_0()
            .flex_shrink(0.)
            .max_w(px(geo::MODE_MAX))
            .px(px(space(SpaceStep::Sm, cx)))
            .gap(px(space(SpaceStep::Xs, cx)))
            .rounded(px(radius(cx)))
            .type_caption(cx)
    }
    fn value_chip(
        option: &ThreadOption,
        current: &ThreadOptionValue,
        queued: Option<&QueuedModeSwitch>,
        open: bool,
        window: &mut Window,
        cx: &mut Context<ChatView>,
    ) -> AnyElement {
        if let Some(ends) = switch(option) {
            return switch_chip(option, current, &ends, window, cx);
        }
        let risky = option.is_mode()
            && (ModeRisk::of(&current.value, &current.name)
                || queued.is_some_and(|queued| queued.risky));
        let value_text = queued.map_or_else(
            || current.name.clone(),
            |queued| format!("{} → {} (next)", current.name, queued.name),
        );
        let value = SharedString::from(value_text.clone());
        let label = SharedString::from(format!("{}: {value_text}", option.name));
        let tooltip = queued.map_or_else(
            || describe(option, current),
            |queued| {
                format!(
                    "{}. Next message switches to {}.",
                    describe(option, current),
                    queued.name
                )
            },
        );
        let id = format!("chat-option-{}", option.id);
        let focus = crate::design::tab_stop(window, cx, format!("{id}-focus"));
        let muted = cx.theme().muted_foreground;
        let ink = if risky {
            cx.theme().warning
        } else {
            cx.theme().foreground
        };
        let button = mode_chip(
            interactive_chip(SharedString::from(format!("{id}-button")), &focus, cx),
            cx,
        )
        .text_color(ink)
        .hover(|chip| chip.bg(cx.theme().list_hover))
        .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
        .when(risky, |chip| {
            chip.child(Icon::new(IconName::TriangleAlert).xsmall().text_color(ink))
        })
        .child(Icon::new(icon(option)).xsmall().text_color(muted))
        .child(
            div()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .child(value.clone()),
        )
        .child(Icon::new(IconName::ChevronDown).xsmall().text_color(muted));
        let handles: Vec<FocusHandle> = option
            .values
            .iter()
            .map(|value| crate::design::tab_stop(window, cx, format!("{id}-{}-focus", value.value)))
            .collect();
        let chosen = option
            .values
            .iter()
            .position(|value| value.value == current.value)
            .unwrap_or(0);
        reported(
            ElementId::Name(id.into()),
            Facts {
                value: Some(value),
                focus: Some(focus.clone()),
                ..Facts::button(label)
            },
            mode_opener(option, button, focus, &handles, chosen, open, cx),
        )
        .min_w_0()
        .flex_shrink(0.)
        .max_w(px(geo::MODE_MAX))
        .into_any_element()
    }
    fn mode_opener(
        option: &ThreadOption,
        button: impl IntoElement + 'static,
        chip: FocusHandle,
        handles: &[FocusHandle],
        chosen: usize,
        open: bool,
        cx: &mut Context<ChatView>,
    ) -> impl IntoElement {
        let weak = cx.weak_entity();
        let opened = weak.clone();
        let opened_handles = handles.to_vec();
        let opened_option = option.id.clone();
        let closed = weak.clone();
        let escaped = weak.clone();
        let escape_focus = chip.clone();
        let content_option = option.clone();
        let content_handles = handles.to_vec();
        div()
            .capture_key_down(move |event: &KeyDownEvent, window, cx| {
                if open && event.keystroke.key == "escape" {
                    _ = escaped.update(cx, ChatView::close_composer_menu);
                    window.focus(&escape_focus, cx);
                    cx.stop_propagation();
                }
            })
            .child(
                Popover::new(format!("{}-popover", option.id))
                    .anchor(Anchor::BottomLeft)
                    .appearance(false)
                    .open(open)
                    .on_open_change(move |open, window, cx| {
                        if *open {
                            _ = opened.update(cx, |this, cx| {
                                this.open_composer_menu(
                                    ComposerMenu::Mode(opened_option.clone()),
                                    cx,
                                );
                                this.composer_scroll.scroll_to_item(chosen);
                            });
                            window.focus(&opened_handles[chosen], cx);
                        } else {
                            _ = closed.update(cx, ChatView::close_composer_menu);
                        }
                    })
                    .trigger(PopoverTrigger(button))
                    .content(move |_, _window, cx| {
                        weak.update(cx, |this, cx| {
                            mode_menu(
                                &content_option,
                                &weak,
                                &content_handles,
                                &chip,
                                &this.composer_scroll,
                                cx,
                            )
                        })
                        .unwrap_or_else(|_| div().into_any_element())
                    }),
            )
    }
    fn mode_row(
        option: &ThreadOption,
        value: &ThreadOptionValue,
        focus: &FocusHandle,
        weak: &WeakEntity<ChatView>,
        chip: &FocusHandle,
        cx: &mut Context<ChatView>,
    ) -> AnyElement {
        let id = format!("chat-option-{}-{}", option.id, value.value);
        let chosen = value.value == option.value;
        let risky = option.is_mode() && ModeRisk::of(&value.value, &value.name);
        let mark = format!("{id}-risk");
        let spoken = value.name.clone();
        let row_weak = weak.clone();
        let row_option = option.clone();
        let row_value = value.clone();
        let chip = chip.clone();
        let line = h_flex()
            .w_full()
            .items_center()
            .gap(px(space(SpaceStep::Sm, cx)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(value_line(value, risky, &mark, cx)),
            )
            .when(chosen, |line| {
                line.child(
                    Icon::new(IconName::Check)
                        .xsmall()
                        .text_color(cx.theme().muted_foreground),
                )
            });
        let button = interactive_chip(ElementId::Name(format!("{id}-button").into()), focus, cx)
            .w_full()
            .rounded(px(radius(cx)))
            .h(px(if value.description.is_some() {
                design::ROW_TWO_LINE
            } else {
                design::ROW_ONE_LINE
            }))
            .px(px(space(SpaceStep::Sm, cx)))
            .py(px(space(SpaceStep::Xs, cx)))
            .when(chosen, |row| row.chosen(cx))
            .when(!chosen, |row| {
                row.hover(|row| row.bg(cx.theme().list_hover))
            })
            .on_click(move |_, window, cx| {
                pick_mode(&row_weak, &row_option, &row_value, &chip, window, cx);
            })
            .child(line);
        reported(
            id,
            Facts {
                role: Role::MenuItem,
                selected: Some(chosen),
                focus: Some(focus.clone()),
                ..Facts::button(spoken)
            },
            button,
        )
        .into_any_element()
    }
    fn mode_divider(option: &ThreadOption, cx: &App) -> AnyElement {
        div()
            .id(ElementId::Name(
                format!("chat-option-{}-divider", option.id).into(),
            ))
            .ui_observe_as(Facts::label("Mode divider", "divider"))
            .w_full()
            .px(px(space(SpaceStep::Xs, cx)))
            .py(px(space(SpaceStep::Xs, cx)))
            .child(design::hairline(cx))
            .into_any_element()
    }
    fn mode_menu(
        option: &ThreadOption,
        weak: &WeakEntity<ChatView>,
        handles: &[FocusHandle],
        chip: &FocusHandle,
        scroll: &ScrollHandle,
        cx: &mut Context<ChatView>,
    ) -> AnyElement {
        let keys = weak.clone();
        let keys_handles = handles.to_vec();
        let keys_chip = chip.clone();
        let keys_scroll = scroll.clone();
        let action_weak = weak.clone();
        let action_handles = handles.to_vec();
        let action_chip = chip.clone();
        let action_option = option.clone();
        let action_values = option.values.clone();
        let mut rows: Vec<AnyElement> = Vec::new();
        for (value, focus) in option.values.iter().zip(handles) {
            if is_approve_all_mode(&value.value) && !rows.is_empty() {
                rows.push(mode_divider(option, cx));
            }
            rows.push(mode_row(option, value, focus, weak, chip, cx));
        }
        design::popover::card(
            "chat-mode-menu",
            design::popover::Width::At(design::popover::NARROW),
            cx,
        )
        .key_context(CHAT_MENU)
        .track_scroll(scroll)
        .overflow_y_scroll()
        .max_h(px(geo::MODE_MENU_MAX))
        .on_action(move |_: &PickComposerRow, window, cx| {
            if let Some(value) = action_handles
                .iter()
                .position(|focus| focus.is_focused(window))
                .and_then(|at| action_values.get(at))
            {
                cx.stop_propagation();
                pick_mode(
                    &action_weak,
                    &action_option,
                    value,
                    &action_chip,
                    window,
                    cx,
                );
            }
        })
        .capture_key_down(move |event: &KeyDownEvent, window, cx| {
            let key = event.keystroke.key.as_str();
            match key {
                "up" | "down" if !keys_handles.is_empty() => {
                    let step = if key == "down" { 1 } else { -1 };
                    let len = keys_handles.len().cast_signed();
                    let next = keys_handles
                        .iter()
                        .position(|focus| focus.is_focused(window))
                        .map_or(0, |at| {
                            usize::try_from((at.cast_signed() + step).rem_euclid(len)).unwrap_or(0)
                        });
                    window.focus(&keys_handles[next], cx);
                    keys_scroll.scroll_to_item(next);
                    cx.stop_propagation();
                }
                "tab" | "escape" => {
                    _ = keys.update(cx, ChatView::close_composer_menu);
                    window.focus(&keys_chip, cx);
                    cx.stop_propagation();
                }
                _ => {}
            }
        })
        .children(rows)
        .vertical_scrollbar(scroll)
        .ui_container()
        .into_any_element()
    }
    enum Click<'a> {
        Send(&'a ThreadOptionValue),
        Confirm(&'a ThreadOptionValue),
    }
    fn clicked<'a>(option: &ThreadOption, live: bool, ends: &Ends<'a>) -> Click<'a> {
        if live {
            Click::Send(ends.off)
        } else if asks_first(option, ends.on) {
            Click::Confirm(ends.on)
        } else {
            Click::Send(ends.on)
        }
    }
    fn asks_first(option: &ThreadOption, on: &ThreadOptionValue) -> bool {
        option.is_mode() && ModeRisk::of(&on.value, &on.name)
    }
    fn switch_text(
        option: &ThreadOption,
        current: &ThreadOptionValue,
        live: bool,
    ) -> (SharedString, String) {
        let label = SharedString::from(format!("{}: {}", option.name, current.name));
        let hint = if live { "Turn it off." } else { "Turn it on." };
        (label, format!("{}. {hint}", describe(option, current)))
    }
    fn switch_chip(
        option: &ThreadOption,
        current: &ThreadOptionValue,
        ends: &Ends<'_>,
        window: &mut Window,
        cx: &mut Context<ChatView>,
    ) -> AnyElement {
        let live = current.value == ends.on.value;
        let risky = asks_first(option, ends.on);
        let (label, tooltip) = switch_text(option, current, live);
        let id = format!("chat-option-{}", option.id);
        let focus = crate::design::tab_stop(window, cx, format!("{id}-focus"));
        let weak = cx.weak_entity();
        let (target, confirm) = match clicked(option, live, ends) {
            Click::Send(target) => (target, false),
            Click::Confirm(target) => (target, true),
        };
        let switch = PendingModeSwitch {
            option: option.id.clone(),
            value: target.value.clone(),
            name: target.name.clone(),
            risky: confirm,
        };
        let confirm_focus = focus.clone();
        let flip = move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
            choose_mode(&weak, switch.clone(), &confirm_focus, window, cx);
        };
        let (fill, ink) = if risky {
            (cx.theme().warning, cx.theme().warning_foreground)
        } else {
            (cx.theme().primary, cx.theme().primary_foreground)
        };
        let icon_color = if live {
            ink
        } else {
            cx.theme().muted_foreground
        };
        let mark = risky.then(|| {
            Icon::new(IconName::TriangleAlert)
                .xsmall()
                .text_color(if live { ink } else { cx.theme().warning })
        });
        let toggle = mode_chip(
            interactive_chip(ElementId::Name(format!("{id}-button").into()), &focus, cx),
            cx,
        )
        .when(live, |chip| chip.bg(fill).text_color(ink))
        .when(!live, |chip| {
            chip.text_color(cx.theme().foreground)
                .hover(|chip| chip.bg(cx.theme().list_hover))
        })
        .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
        .on_click(flip)
        .child(Icon::new(icon(option)).xsmall().text_color(icon_color))
        .child(
            div()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .child(option.name.clone()),
        )
        .children(mark);
        reported(
            ElementId::Name(id.into()),
            Facts {
                value: Some(current.name.clone().into()),
                selected: Some(live),
                focus: Some(focus),
                ..Facts::button(label)
            },
            toggle,
        )
        .min_w_0()
        .flex_shrink(0.)
        .max_w(px(geo::MODE_MAX))
        .into_any_element()
    }
    fn pick_mode(
        weak: &WeakEntity<ChatView>,
        option: &ThreadOption,
        value: &ThreadOptionValue,
        chip: &FocusHandle,
        window: &mut Window,
        cx: &mut App,
    ) {
        let risky = option.is_mode() && ModeRisk::of(&value.value, &value.name);
        let (option_id, value_id, name) =
            (option.id.clone(), value.value.clone(), value.name.clone());
        _ = weak.update(cx, ChatView::close_composer_menu);
        choose_mode(
            weak,
            PendingModeSwitch {
                option: option_id,
                value: value_id,
                name,
                risky,
            },
            chip,
            window,
            cx,
        );
    }
    #[cfg(test)]
    mod tests;
}
mod mode_switch {
    use crate::design::note::warning_surface;
    use crate::design::{self, SpaceStep, radius, space};
    use crate::kagan::chat::thread_option::send;
    use crate::kagan::chat::view::ChatView;
    use crate::theme::TypeScale as _;
    use crate::ui_observe::UiObserveExt as _;
    use crate::ui_registry::Facts;
    use gpui::prelude::FluentBuilder as _;
    use gpui::{
        AnyElement, App, Context, FocusHandle, Focusable as _, InteractiveElement as _,
        IntoElement, KeyDownEvent, ParentElement as _, Styled as _, WeakEntity, Window, div, px,
    };
    use kg_kit::component::ActiveTheme as _;
    use kg_kit::component::{Icon, Sizable as _, h_flex, v_flex};
    use kg_kit::icons::IconName;
    #[derive(Clone)]
    pub(super) struct PendingModeSwitch {
        pub(super) option: String,
        pub(super) value: String,
        pub(super) name: String,
        pub(super) risky: bool,
    }
    pub(super) struct QueuedModeSwitch {
        pub(super) option: String,
        pub(super) value: String,
        pub(super) name: String,
        pub(super) risky: bool,
        action: Option<crate::kagan::PersonAction>,
    }
    impl ChatView {
        pub(super) fn turn_open(&self, cx: &App) -> bool {
            self.answering(cx)
        }
        pub(super) fn request_mode_switch(
            &mut self,
            switch: PendingModeSwitch,
            cx: &mut Context<Self>,
        ) {
            self.pending_mode_switch = Some(switch);
            cx.notify();
        }
        fn take_pending_mode(
            &mut self,
        ) -> Option<(PendingModeSwitch, Option<crate::kagan::PersonAction>)> {
            let action = crate::kagan::person::person_action();
            if self
                .pending_mode_switch
                .as_ref()
                .is_some_and(|switch| switch.risky)
                && action.is_none()
            {
                return None;
            }
            Some((self.pending_mode_switch.take()?, action))
        }
        pub(super) fn apply_pending_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            let Some((switch, action)) = self.take_pending_mode() else {
                return;
            };
            self.queued_mode_switch = None;
            self.choose(switch.option, switch.value, action.as_ref(), cx);
            let focus = self.prompt.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
            cx.notify();
        }
        pub(super) fn queue_pending_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            let Some((switch, action)) = self.take_pending_mode() else {
                return;
            };
            self.queued_mode_switch = Some(QueuedModeSwitch {
                option: switch.option,
                value: switch.value,
                name: switch.name,
                risky: switch.risky,
                action,
            });
            let focus = self.prompt.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
            cx.notify();
        }
        pub(super) fn cancel_pending_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            if self.pending_mode_switch.take().is_none() {
                return;
            }
            let focus = self.prompt.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
            cx.notify();
        }
        pub(super) fn flush_queued_mode(&mut self, cx: &mut Context<Self>) {
            let Some(switch) = self.queued_mode_switch.take() else {
                return;
            };
            self.choose(switch.option, switch.value, switch.action.as_ref(), cx);
            cx.notify();
        }
    }
    pub(super) fn banner(view: &ChatView, cx: &mut Context<ChatView>) -> Option<AnyElement> {
        let switch = view.pending_mode_switch.as_ref()?;
        let title: gpui::SharedString =
            format!("Switch to {} while agent is running?", switch.name).into();
        let (fill, edge) = warning_surface(cx);
        let now_weak = cx.weak_entity();
        let next_weak = cx.weak_entity();
        let cancel_weak = cx.weak_entity();
        let escape_weak = cx.weak_entity();
        let now = if switch.risky {
            design::Button::warning("chat-mode-switch-now", "Apply now")
        } else {
            design::Button::primary("chat-mode-switch-now", "Apply now")
        }
        .on_click(move |_, window, cx| {
            _ = now_weak.update(cx, |this, cx| this.apply_pending_mode(window, cx));
        })
        .into_any_element();
        let next = design::Button::secondary("chat-mode-switch-next", "Apply on next message")
            .on_click(move |_, window, cx| {
                _ = next_weak.update(cx, |this, cx| this.queue_pending_mode(window, cx));
            })
            .into_any_element();
        let cancel = design::Button::quiet("chat-mode-switch-cancel", "Cancel")
            .on_click(move |_, window, cx| {
                _ = cancel_weak.update(cx, |this, cx| this.cancel_pending_mode(window, cx));
            })
            .into_any_element();
        Some(
        v_flex()
            .id("chat-mode-switch")
            .ui_observe_as(Facts::label("Mode switch", title.clone()))
            .w_full()
            .gap(px(space(SpaceStep::Xs, cx)))
            .rounded(px(radius(cx)))
            .border_1()
            .border_color(edge)
            .bg(fill)
            .px(px(space(SpaceStep::Sm, cx)))
            .py(px(space(SpaceStep::Xs, cx)))
            .capture_key_down(move |event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    _ = escape_weak.update(cx, |this, cx| {
                        this.cancel_pending_mode(window, cx);
                    });
                    cx.stop_propagation();
                }
            })
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap(px(space(SpaceStep::Xs, cx)))
                    .when(switch.risky, |row| {
                        row.child(
                            Icon::new(IconName::TriangleAlert)
                                .xsmall()
                                .text_color(cx.theme().warning),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .type_body(cx)
                            .text_color(cx.theme().foreground)
                            .child(title),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .type_caption(cx)
                    .text_color(cx.theme().muted_foreground)
                    .child(
                        "Apply now sends the new mode immediately (and approves any waiting prompt). Next message keeps this turn uninterrupted.",
                    ),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap(px(space(SpaceStep::Sm, cx)))
                    .child(now)
                    .child(next)
                    .child(cancel),
            )
            .into_any_element(),
    )
    }
    pub(super) fn choose_mode(
        weak: &WeakEntity<ChatView>,
        switch: PendingModeSwitch,
        chip: &FocusHandle,
        window: &mut Window,
        cx: &mut App,
    ) {
        if switch.risky && crate::kagan::person::with_person_action(|_| ()).is_none() {
            return;
        }
        let open = weak.read_with(cx, ChatView::turn_open).unwrap_or(false);
        if open {
            _ = weak.update(cx, |this, cx| this.request_mode_switch(switch, cx));
            window.focus(chip, cx);
            return;
        }
        let PendingModeSwitch {
            option,
            value,
            name,
            risky,
        } = switch;
        if risky {
            ask(weak, &name, &option, &value, chip, window, cx);
        } else {
            crate::kagan::person::with_person_action(|action| {
                send(weak, &option, &value, action, cx);
            });
            window.focus(chip, cx);
        }
    }
    pub(super) fn ask(
        weak: &WeakEntity<ChatView>,
        name: &str,
        option: &str,
        value: &str,
        chip: &FocusHandle,
        window: &mut Window,
        cx: &mut App,
    ) {
        if crate::kagan::person::with_person_action(|_| ()).is_none() {
            return;
        }
        let weak = weak.clone();
        let chip = chip.clone();
        let (name, option, value) = (name.to_owned(), option.to_owned(), value.to_owned());
        let description = format!("{name} lets the agent act without asking you first.");
        let title = format!("Turn on {name}?");
        let confirm_focus = cx.focus_handle().tab_stop(true);
        let footer_focus = confirm_focus.clone();
        crate::design::modal::Modal::new()
            .title(title)
            .description_text(description)
            .footer(move |_, cx| {
                crate::kagan::controls::confirm_footer(
                    "chat-mode-switch",
                    "Turn it on",
                    &footer_focus,
                    cx.theme().warning,
                    cx.theme().warning_foreground,
                    cx,
                )
                .into_any_element()
            })
            .on_ok(move |_, cx| {
                crate::kagan::person::with_person_action(|action| {
                    send(&weak, &option, &value, action, cx);
                })
                .is_some()
            })
            .on_close(move |window, cx| window.focus(&chip, cx))
            .open(window, cx);
        window.focus(&confirm_focus, cx);
    }
}
mod option_menu {
    use crate::kagan::chat::option_menu::state::{Menu, ModelEntry, ProviderTab, SEARCH};
    use crate::kagan::chat::thread_option::MODEL;
    use crate::kagan::chat::view::{ActivePopover, ChatView, Handoff};
    use crate::kagan::search::SearchCard;
    use gpui::{Context, Focusable as _, Window};
    use kg_domain::{Op, OpResult, ProgramOp, ProviderCatalog, ThreadOption};
    use kg_kit::component::input::InputEvent;
    mod card {
        use crate::design::{
            self, SpaceStep, choice::ChoiceExt as _, fixed, geometry::composer as geo, radius,
            space,
        };
        use crate::kagan::chat::chip::interactive_chip;
        use crate::kagan::chat::option_menu::state::{Menu, ModelEntry, SEARCH, count_line, place};
        use crate::kagan::chat::option_menu::toggle::toggle_row;
        use crate::kagan::chat::thread_option;
        use crate::kagan::chat::view::{ChatView, Handoff};
        use crate::kagan::controls::reported;
        use crate::kagan::search::CardAction;
        use crate::theme::TypeScale as _;
        use crate::ui_observe::UiObserveExt as _;
        use crate::ui_registry::Facts;
        use gpui::prelude::FluentBuilder as _;
        use gpui::{
            AnyElement, App, Context, ElementId, InteractiveElement as _, IntoElement,
            KeyDownEvent, ParentElement as _, Role, SharedString, StatefulInteractiveElement as _,
            Styled as _, WeakEntity, Window, div, px,
        };
        use kg_domain::{ThreadOption, ThreadOptionValue};
        use kg_kit::component::ActiveTheme as _;
        use kg_kit::component::input::Input;
        use kg_kit::component::scroll::ScrollableElement as _;
        use kg_kit::component::tooltip::Tooltip;
        use kg_kit::component::{FocusableExt as _, Icon, Sizable as _, h_flex, v_flex};
        fn section(
            option: &ThreadOption,
            weak: &WeakEntity<ChatView>,
            window: &mut Window,
            cx: &mut Context<ChatView>,
        ) -> AnyElement {
            let id = format!("chat-group-{}", option.id);
            let title = title(&option.name, &format!("{id}-title"), cx);
            let pills = h_flex()
                .flex_wrap()
                .gap(px(space(SpaceStep::Xs, cx)))
                .px(px(space(SpaceStep::Sm, cx)))
                .children(option.values.iter().map(|value| {
                    let (chosen, pill) =
                        (value.value == option.value, format!("{id}-{}", value.value));
                    let toggle_id = ElementId::Name(format!("{pill}-button").into());
                    let focus = crate::design::tab_stop(window, cx, toggle_id.clone());
                    let picked = weak.clone();
                    let option_id = option.id.clone();
                    let picked_value = value.value.clone();
                    let name = value.name.clone();
                    let tip = value.description.clone().unwrap_or_else(|| name.clone());
                    let pill_button = interactive_chip(toggle_id, &focus, cx)
                        .h(px(fixed::PILL))
                        .px(px(space(SpaceStep::Sm, cx)))
                        .rounded(px(radius(cx) / 2.))
                        .type_caption(cx)
                        .text_color(if chosen {
                            cx.theme().foreground
                        } else {
                            cx.theme().muted_foreground
                        })
                        .when(chosen, |b| {
                            b.border_color(cx.theme().border)
                                .bg(cx.theme().secondary)
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                        })
                        .when(!chosen, |b| b.hover(|b| b.bg(cx.theme().list_hover)))
                        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                        .on_click(move |_, _, cx| {
                            crate::kagan::person::with_person_action(|action| {
                                thread_option::send(&picked, &option_id, &picked_value, action, cx);
                            });
                        })
                        .child(name);
                    reported(
                        pill,
                        Facts {
                            role: Role::RadioButton,
                            selected: Some(chosen),
                            value: Some(value.name.clone().into()),
                            focus: Some(focus),
                            ..Facts::button(format!("{}: {}", option.name, value.name))
                        },
                        pill_button,
                    )
                }));
            v_flex()
                .id(id)
                .pb(px(space(SpaceStep::Xs, cx)))
                .child(title)
                .child(pills)
                .into_any_element()
        }
        fn provider_mark(provider: &str, label: &str, color: gpui::Hsla, cx: &App) -> AnyElement {
            let slot = px(fixed::MARK_SLOT);
            if let Some(path) = crate::kagan::picker::mark::command_mark(provider) {
                return gpui::svg()
                    .path(path)
                    .size(slot)
                    .text_color(color)
                    .into_any_element();
            }
            if let Some(bytes) = crate::HostClient::try_global(cx)
                .and_then(|client| client.saved_icon_for_line(provider, cx))
            {
                return Icon::default()
                    .data(bytes.as_ref())
                    .with_size(slot)
                    .text_color(color)
                    .into_any_element();
            }
            let letter = label
                .chars()
                .next()
                .map_or_else(|| "?".to_owned(), |c| c.to_uppercase().to_string());
            div()
                .size(slot)
                .rounded(px(radius(cx)))
                .bg(cx.theme().border)
                .flex()
                .items_center()
                .justify_center()
                .type_caption(cx)
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(color)
                .child(letter)
                .into_any_element()
        }
        fn provider_tabs(
            menu: &Menu,
            weak: &WeakEntity<ChatView>,
            window: &mut Window,
            cx: &mut Context<ChatView>,
        ) -> AnyElement {
            let border = cx.theme().border;
            let fg = cx.theme().foreground;
            let muted = cx.theme().muted_foreground;
            let hover_bg = cx.theme().list_hover;
            let active_tab = menu.active_provider.as_str();
            let r = radius(cx) / 2.;
            h_flex()
                .id("chat-option-providers")
                .w_full()
                .flex_shrink_0()
                .px(px(space(SpaceStep::Xs, cx)))
                .pt(px(space(SpaceStep::Xs, cx)))
                .gap(px(space(SpaceStep::Xs, cx)))
                .border_b_1()
                .border_color(border)
                .overflow_x_scroll()
                .children(menu.providers.iter().map(|tab| {
                    let active = tab.command == active_tab;
                    let id = format!("chat-option-provider-{}", tab.command);
                    let focus = crate::design::tab_stop(
                        window,
                        cx,
                        ElementId::Name(format!("{id}-focus").into()),
                    );
                    let command = tab.command.clone();
                    let tip = if tab.current {
                        tab.label.clone()
                    } else {
                        format!("{} · Handoff", tab.label)
                    };
                    let picked = weak.clone();
                    let color = if active { fg } else { muted };
                    let button = interactive_chip(
                        ElementId::Name(format!("{id}-button").into()),
                        &focus,
                        cx,
                    )
                    .relative()
                    .h(px(design::ROW_ONE_LINE))
                    .px(px(space(SpaceStep::Sm, cx)))
                    .flex_shrink_0()
                    .items_center()
                    .justify_center()
                    .when(!active, |b| b.hover(move |b| b.bg(hover_bg).rounded(px(r))))
                    .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                    .on_click(move |_, window, cx| {
                        _ = picked.update(cx, |this, cx| {
                            this.select_provider_tab(command.clone(), window, cx);
                        });
                    })
                    .child(provider_mark(&tab.command, &tab.label, color, cx))
                    .when(active, |b| {
                        b.child(
                            div()
                                .absolute()
                                .left_0()
                                .right_0()
                                .bottom_0()
                                .h(px(design::FOCUS_WIDTH))
                                .bg(fg),
                        )
                    });
                    reported(
                        id,
                        Facts {
                            role: Role::Tab,
                            selected: Some(active),
                            focus: Some(focus),
                            ..Facts::button(tab.label.clone())
                        },
                        button,
                    )
                }))
                .into_any_element()
        }
        pub(super) fn card(
            menu: &Menu,
            options: &[ThreadOption],
            handoff: Option<&Handoff>,
            weak: &WeakEntity<ChatView>,
            column: Option<gpui::Bounds<gpui::Pixels>>,
            window: &mut Window,
            cx: &mut Context<ChatView>,
        ) -> AnyElement {
            let has_models = menu.model.is_some() || !menu.card.search.all.is_empty();
            let searching = !menu.card.search.query.is_empty();
            let viewing_current = menu.active_provider == menu.stem;
            let border = cx.theme().border;
            let mut outer = v_flex().w_full().max_h(px(geo::OPTION_CARD_MAX));
            if has_models {
                if menu.providers.len() > 1 {
                    outer = outer.child(provider_tabs(menu, weak, window, cx));
                }
                outer = outer.child(
                    div()
                        .flex_shrink_0()
                        .border_b_1()
                        .border_color(border)
                        .child(search(menu, weak, cx)),
                );
            }
            let mut content = v_flex().id("chat-option-body").overflow_y_scrollbar();
            if has_models {
                let name = menu
                    .model
                    .as_ref()
                    .map_or("Model", |model| model.name.as_str());
                content = content
                    .when(searching, |body| {
                        let text = format!(
                            "{} of {}",
                            menu.card.search.matches.len(),
                            menu.card.search.all.len()
                        );
                        body.child(count_line("chat-option-count", "Matches", text, cx))
                    })
                    .child(if !searching && !viewing_current {
                        let label = menu
                            .providers
                            .iter()
                            .find(|tab| tab.command == menu.active_provider)
                            .map_or_else(|| menu.active_provider.clone(), |tab| tab.label.clone());
                        provider_header(&menu.active_provider, &label, cx)
                    } else {
                        title(name, "chat-model-title", cx)
                    })
                    .child(model_list(menu, menu.model.as_ref(), handoff, weak, cx));
            }
            if handoff.is_none() && viewing_current && !searching {
                let secondary: Vec<_> = options
                    .iter()
                    .filter(|option| {
                        !option.is_mode()
                            && !option.is(crate::kagan::chat::thread_option::MODEL)
                            && option.current().is_some()
                    })
                    .collect();
                for (idx, option) in secondary.into_iter().enumerate() {
                    let row_el = match thread_option::switch(option) {
                        Some(ends) => div()
                            .border_t_1()
                            .border_color(border)
                            .child(toggle_row(option, &ends, weak, window, cx))
                            .into_any_element(),
                        None => div()
                            .when(idx == 0 && has_models, |d| {
                                d.border_t_1().border_color(border)
                            })
                            .child(section(option, weak, window, cx))
                            .into_any_element(),
                    };
                    content = content.child(row_el);
                }
            }
            let column = place(window, column);
            design::popover::card(
                "chat-option-overlay",
                design::popover::Width::At(
                    f32::from(column.size.width).min(design::popover::MODEL),
                ),
                cx,
            )
            .max_h(px(geo::OPTION_CARD_MAX))
            .overflow_hidden()
            .child(outer.child(content))
            .ui_container()
            .into_any_element()
        }
        fn model_list(
            menu: &Menu,
            model: Option<&ThreadOption>,
            handoff: Option<&Handoff>,
            weak: &WeakEntity<ChatView>,
            cx: &mut Context<ChatView>,
        ) -> AnyElement {
            let searching = !menu.card.search.query.is_empty();
            let rows: Vec<AnyElement> = if menu.card.search.matches.is_empty() {
                vec![design::popover::empty_row(
                    "chat-option-empty",
                    "No models match.",
                    "No models match.".to_owned(),
                    cx,
                )]
            } else {
                let mut rows = Vec::new();
                let mut grouped: Option<&str> = None;
                for (index, entry) in menu.card.search.matches.iter().enumerate() {
                    if searching
                        && !entry.current_provider
                        && grouped != Some(entry.provider.as_str())
                    {
                        grouped = Some(entry.provider.as_str());
                        rows.push(group_title(entry, cx));
                    }
                    rows.push(row(menu, model, entry, handoff, index, weak, cx));
                }
                rows
            };
            design::popover::scrolled_list_with(
                "chat-option-list",
                &menu.card.scroll,
                px(geo::OPTION_LIST_MAX),
                rows,
                cx.theme().popover,
                design::popover::ListOptions {
                    min_h: Some(menu.card.list_h),
                    pad_right: Some(px(geo::OPTION_GUTTER)),
                    fade_ids: Some(("chat-option-fade-top", "chat-option-fade")),
                    facts: None,
                },
                cx,
            )
            .into_any_element()
        }
        fn title(text: &str, id: &str, cx: &App) -> AnyElement {
            div()
                .pt(px(space(SpaceStep::Sm, cx)))
                .child(count_line(id.to_owned(), text, text.to_owned(), cx))
                .into_any_element()
        }
        fn search(menu: &Menu, weak: &WeakEntity<ChatView>, cx: &Context<ChatView>) -> AnyElement {
            let keys = weak.clone();
            div()
                .pt(px(space(SpaceStep::Sm, cx)))
                .pb(px(space(SpaceStep::Sm, cx)))
                .child(
                    div()
                        .id("chat-option-search")
                        .ui_observe_as(Facts::input(SEARCH, &menu.card.input, cx))
                        .child(
                            Input::new(&menu.card.input)
                                .focus_ring(false)
                                .text_size(px(crate::theme::type_body(cx)))
                                .small(),
                        ),
                )
                .capture_key_down(move |event: &KeyDownEvent, window, cx| {
                    let Some(action) = CardAction::from_key(event.keystroke.key.as_str()) else {
                        return;
                    };
                    cx.stop_propagation();
                    _ = keys.update(cx, |this, cx| match action {
                        CardAction::Step(delta) => this.option_menu_step(delta, cx),
                        CardAction::Pick => this.option_menu_pick(window, cx),
                        CardAction::Close => this.close_option_menu(window, cx),
                    });
                })
                .into_any_element()
        }
        fn provider_header(provider: &str, label: &str, cx: &App) -> AnyElement {
            h_flex()
                .id(SharedString::from(format!("chat-option-group-{provider}")))
                .ui_observe_as(Facts::label(format!("{label} models"), label.to_owned()))
                .px(px(space(SpaceStep::Sm, cx)))
                .pt(px(space(SpaceStep::Sm, cx)))
                .pb(px(space(SpaceStep::Xs, cx)))
                .items_center()
                .gap(px(space(SpaceStep::Xs, cx)))
                .child(provider_mark(provider, label, cx.theme().foreground, cx))
                .child(
                    div()
                        .type_caption(cx)
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(cx.theme().foreground)
                        .child(label.to_owned()),
                )
                .child(
                    div()
                        .type_caption(cx)
                        .text_color(cx.theme().muted_foreground)
                        .child("Handoff"),
                )
                .into_any_element()
        }
        fn group_title(entry: &ModelEntry, cx: &App) -> AnyElement {
            provider_header(&entry.provider, &entry.provider_label, cx)
        }
        fn entry_parts(
            entry: &ModelEntry,
            model: Option<&ThreadOption>,
            handoff: Option<&Handoff>,
        ) -> (String, bool, String, String) {
            if entry.current_provider {
                let (Some(model), Some(value)) = (model, entry.value.as_ref()) else {
                    return (String::new(), false, String::new(), String::new());
                };
                let tip = value
                    .description
                    .as_ref()
                    .map_or_else(|| value.name.clone(), |d| format!("{}. {d}", value.name));
                return (
                    format!("chat-option-row-{}-{}", model.id, value.value),
                    handoff.is_none() && value.value == model.value,
                    value.name.clone(),
                    tip,
                );
            }
            let name = entry
                .value
                .as_ref()
                .map_or_else(|| "default".into(), |value| value.value.clone());
            let chosen = handoff.is_some_and(|handoff| {
                handoff.provider == entry.provider
                    && handoff.model.as_ref().map(|model| model.value.clone())
                        == entry.value.as_ref().map(|value| value.value.clone())
            });
            let observed = entry
                .value
                .as_ref()
                .map_or_else(|| "Default model".into(), |value| value.name.clone());
            let tip = entry.value.as_ref().map_or_else(
                || format!("Start with {}'s default model.", entry.provider_label),
                |value| {
                    value
                        .description
                        .as_ref()
                        .map_or_else(|| value.name.clone(), |d| format!("{}. {d}", value.name))
                },
            );
            (
                format!("chat-option-row-{}-{name}", entry.provider),
                chosen,
                observed,
                tip,
            )
        }
        fn row(
            menu: &Menu,
            model: Option<&ThreadOption>,
            entry: &ModelEntry,
            handoff: Option<&Handoff>,
            index: usize,
            weak: &WeakEntity<ChatView>,
            cx: &mut Context<ChatView>,
        ) -> AnyElement {
            let (id, chosen, observed, tip) = entry_parts(entry, model, handoff);
            if id.is_empty() {
                return div().into_any_element();
            }
            let selected = menu.card.search.cursor == index;
            let hint = SharedString::from(tip.clone());
            let picked = weak.clone();
            let entry = entry.clone();
            let shown = entry.value.clone().unwrap_or(ThreadOptionValue {
                value: "default".into(),
                name: "Default model".into(),
                description: None,
            });
            div()
                .id(SharedString::from(id.clone()))
                .h(px(
                    if entry
                        .value
                        .as_ref()
                        .and_then(|value| value.description.clone())
                        .is_some()
                    {
                        design::ROW_TWO_LINE
                    } else {
                        design::ROW_ONE_LINE
                    },
                ))
                .flex_shrink_0()
                .w_full()
                .px(px(space(SpaceStep::Sm, cx)))
                .flex()
                .items_center()
                .gap(px(space(SpaceStep::Sm, cx)))
                .when(selected || chosen, |row| {
                    row.chosen(cx).rounded(cx.theme().radius)
                })
                .hover(|row| row.bg(cx.theme().list_hover))
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .on_click(move |_, window, cx| {
                    _ = picked.update(cx, |this, cx| {
                        this.pick_entry(entry.clone(), window, cx);
                    });
                })
                .child(
                    div()
                        .id(gpui::ElementId::Name(format!("{id}-text").into()))
                        .ui_container()
                        .flex_1()
                        .min_w_0()
                        .child(thread_option::value_line(
                            &shown,
                            false,
                            &format!("{id}-risk"),
                            cx,
                        )),
                )
                .child(design::choice::slot(
                    chosen.then(|| design::choice::check(format!("{id}-check"), cx)),
                ))
                .ui_observe_as(Facts {
                    role: gpui::Role::MenuItem,
                    selected: Some(chosen),
                    hint: Some(hint),
                    ..Facts::button(observed)
                })
                .into_any_element()
        }
    }
    mod chip {
        use super::card::card;
        use crate::design::{SpaceStep, control_height, popover::PopoverTrigger, radius, space};
        use crate::kagan::chat::chip::interactive_chip;
        use crate::kagan::chat::option_menu::state::{Menu, place};
        use crate::kagan::chat::thread_option;
        use crate::kagan::chat::thread_option::{EFFORT, MODEL};
        use crate::kagan::chat::view::{ActivePopover, ChatView, Handoff};
        use crate::theme::TypeScale as _;
        use crate::ui_observe::UiObserveExt as _;
        use crate::ui_registry::Facts;
        use gpui::{
            Anchor, AnyElement, App, Bounds, Context, InteractiveElement as _, IntoElement,
            KeyDownEvent, ParentElement as _, StatefulInteractiveElement as _, Styled as _, Window,
            div, point, px,
        };
        use kg_domain::{ThreadOption, ThreadOptionValue};
        use kg_kit::component::ActiveTheme as _;
        use kg_kit::component::popover::Popover;
        use kg_kit::component::tooltip::Tooltip;
        use kg_kit::component::{Icon, Sizable as _, h_flex};
        fn headline(
            primary: &ThreadOption,
            rest: &[&ThreadOption],
        ) -> (
            ThreadOptionValue,
            Option<ThreadOptionValue>,
            String,
            String,
            String,
        ) {
            let value = thread_option::current(primary);
            let mut name = format!("{}: {}", primary.name, value.name);
            let mut shown = value.name.clone();
            let mut tip = thread_option::describe(primary, &value);
            let effort = rest
                .iter()
                .copied()
                .find(|option| option.is(EFFORT) && option.id != primary.id)
                .and_then(|option| {
                    let picked = option.current()?.clone();
                    name = format!("{name}, {}: {}", option.name, picked.name);
                    shown = format!("{shown} {}", picked.name);
                    tip = format!("{tip}. {}: {}", option.name, picked.name);
                    Some(picked)
                });
            tip = format!("{tip}. Opens every option the agent offers.");
            (value, effort, name, shown, tip)
        }
        fn chip_label(
            primary: &ThreadOption,
            value: &ThreadOptionValue,
            effort: Option<&ThreadOptionValue>,
            cx: &App,
        ) -> AnyElement {
            let muted = cx.theme().muted_foreground;
            h_flex()
                .min_w_0()
                .items_center()
                .gap(px(space(SpaceStep::Xs, cx)))
                .child(
                    Icon::new(thread_option::icon(primary))
                        .xsmall()
                        .text_color(muted),
                )
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(value.name.clone()),
                )
                .children(effort.map(|picked| {
                    div()
                        .min_w_0()
                        .flex_shrink_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .text_color(muted)
                        .child(picked.name.clone())
                }))
                .into_any_element()
        }
        fn handoff_headline(
            handoff: &Handoff,
        ) -> (
            ThreadOptionValue,
            Option<ThreadOptionValue>,
            String,
            String,
            String,
        ) {
            let value = handoff.model.clone().unwrap_or(ThreadOptionValue {
                value: "default".into(),
                name: "Default".into(),
                description: None,
            });
            let shown = format!("{} · {}", handoff.provider_label, value.name);
            let name = format!("Model: {shown}");
            let tip = format!(
                "Handoff to a new {} thread with {}. Opens every option the agent offers.",
                handoff.provider_label, value.name
            );
            (value, None, name, shown, tip)
        }
        fn handoff_label(handoff: &Handoff, cx: &App) -> AnyElement {
            let text = handoff.model.as_ref().map_or_else(
                || format!("{} · Default", handoff.provider_label),
                |model| format!("{} · {}", handoff.provider_label, model.name),
            );
            h_flex()
                .min_w_0()
                .items_center()
                .gap(px(space(SpaceStep::Xs, cx)))
                .child(crate::kagan::chat::handoff::mark(&handoff.provider, cx))
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(text),
                )
                .into_any_element()
        }
        fn no_model_headline(
            who: &str,
        ) -> (
            ThreadOptionValue,
            Option<ThreadOptionValue>,
            String,
            String,
            String,
        ) {
            (
                ThreadOptionValue {
                    value: "default".into(),
                    name: "Default".into(),
                    description: None,
                },
                None,
                format!("Model: {who}"),
                who.to_owned(),
                format!("Opens every option the agent offers. {who}."),
            )
        }
        fn no_model_label(shown: &str, cx: &App) -> AnyElement {
            h_flex()
                .min_w_0()
                .items_center()
                .gap(px(space(SpaceStep::Xs, cx)))
                .child(
                    Icon::new(kg_kit::icons::IconName::Cpu)
                        .xsmall()
                        .text_color(cx.theme().muted_foreground),
                )
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(shown.to_owned()),
                )
                .into_any_element()
        }
        pub(in crate::kagan::chat) fn model_chip(
            view: &ChatView,
            rest: &[&ThreadOption],
            menu: Option<&Menu>,
            window: &mut Window,
            cx: &mut Context<ChatView>,
        ) -> AnyElement {
            let primary = rest
                .iter()
                .copied()
                .find(|option| option.is(MODEL))
                .or_else(|| rest.first().copied());
            let (value, effort, name, shown, tip) = match (view.handoff.as_ref(), primary) {
                (Some(handoff), _) => handoff_headline(handoff),
                (None, Some(primary)) => headline(primary, rest),
                (None, None) => no_model_headline(&view.who(cx)),
            };
            let focus = crate::design::tab_stop(window, cx, "chat-model-chip-focus");
            let muted = cx.theme().muted_foreground;
            let label: AnyElement = match (view.handoff.as_ref(), primary) {
                (Some(handoff), _) => handoff_label(handoff, cx),
                (None, Some(primary)) => chip_label(primary, &value, effort.as_ref(), cx),
                (None, None) => no_model_label(&shown, cx),
            };
            let button = interactive_chip("chat-model-chip-button", &focus, cx)
                .h(px(control_height(cx)))
                .min_w_0()
                .flex_shrink(1.)
                .px(px(space(SpaceStep::Sm, cx)))
                .gap(px(space(SpaceStep::Xs, cx)))
                .rounded(px(radius(cx)))
                .type_caption(cx)
                .text_color(cx.theme().foreground)
                .hover(|chip| chip.bg(cx.theme().list_hover))
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .child(label)
                .child(
                    Icon::new(kg_kit::icons::IconName::ChevronDown)
                        .xsmall()
                        .text_color(muted),
                );
            let weak = cx.weak_entity();
            let opened = weak.clone();
            let content = weak.clone();
            let escape = weak;
            let boundary = if menu.is_some() {
                place(window, view.frame_bounds.bounds("chat-column"))
            } else {
                Bounds::new(point(px(0.), px(0.)), window.viewport_size())
            };
            div()
                .id("chat-model-chip")
                .ui_observe_as(Facts {
                    value: Some(shown.into()),
                    focus: Some(focus),
                    ..Facts::button(name)
                })
                .min_w_0()
                .flex_shrink(1.)
                .capture_key_down(move |event: &KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" {
                        cx.stop_propagation();
                        _ = escape.update(cx, |this, cx| this.close_option_menu(window, cx));
                    }
                })
                .child(
                    Popover::new("chat-options-popover")
                        .anchor(Anchor::BottomLeft)
                        .boundary(boundary)
                        .appearance(false)
                        .open(menu.is_some())
                        .on_open_change(move |open, window, cx| {
                            _ = opened.update(cx, |this, cx| {
                                if *open {
                                    this.open_option_menu(window, cx);
                                } else {
                                    this.close_option_menu(window, cx);
                                }
                            });
                        })
                        .trigger(PopoverTrigger(button))
                        .content(move |_, window, cx| {
                            content
                                .update(cx, |this, cx| match &this.popover {
                                    Some(ActivePopover::Option(m)) => Some(card(
                                        m,
                                        &this.transcript.options,
                                        this.handoff.as_ref(),
                                        &content,
                                        this.frame_bounds.bounds("chat-column"),
                                        window,
                                        cx,
                                    )),
                                    _ => None,
                                })
                                .ok()
                                .flatten()
                                .unwrap_or_else(|| div().into_any_element())
                        }),
                )
                .into_any_element()
        }
    }
    pub(super) mod state {
        use crate::kagan::search::SearchCard;
        use crate::{
            design::{self, SpaceStep, geometry::composer as geo, space},
            theme::TypeScale as _,
            ui_observe::UiObserveExt as _,
            ui_registry::Facts,
        };
        use gpui::IntoElement as _;
        use gpui::{
            AnyElement, App, Bounds, InteractiveElement as _, ParentElement as _, Pixels,
            Styled as _, Window, div, point, px, size,
        };
        use kg_domain::{ThreadOption, ThreadOptionValue};
        use kg_kit::component::ActiveTheme as _;
        #[derive(Clone, Debug, PartialEq, Eq)]
        pub(in crate::kagan::chat) struct ProviderTab {
            pub(in crate::kagan::chat) command: String,
            pub(in crate::kagan::chat) label: String,
            pub(in crate::kagan::chat) current: bool,
        }
        #[derive(Clone, Debug, PartialEq, Eq)]
        pub(in crate::kagan::chat) struct ModelEntry {
            pub(in crate::kagan::chat) provider: String,
            pub(in crate::kagan::chat) provider_label: String,
            pub(in crate::kagan::chat) current_provider: bool,
            pub(in crate::kagan::chat) value: Option<ThreadOptionValue>,
        }
        pub(in crate::kagan::chat) struct Menu {
            pub(super) model: Option<ThreadOption>,
            pub(super) card: SearchCard<ModelEntry>,
            pub(super) stem: String,
            pub(super) label: String,
            pub(super) providers: Vec<ProviderTab>,
            pub(super) active_provider: String,
        }
        pub(super) const SEARCH: &str = "Search models";
        pub(in crate::kagan::chat) fn place(
            window: &Window,
            column: Option<Bounds<Pixels>>,
        ) -> Bounds<Pixels> {
            let whole = Bounds::new(point(px(0.), px(0.)), window.viewport_size());
            let Some(column) = column else {
                return whole;
            };
            Bounds::new(
                point(column.origin.x, whole.origin.y),
                size(column.size.width, whole.size.height),
            )
        }
        pub(in crate::kagan::chat) fn overlay(
            id: &'static str,
            cx: &App,
            children: Vec<AnyElement>,
        ) -> AnyElement {
            design::popover::card(id, design::popover::Width::Column, cx)
                .flex()
                .flex_col()
                .max_h(px(geo::OPTION_HEIGHT))
                .children(children)
                .ui_container()
                .into_any_element()
        }
        pub(in crate::kagan::chat) fn count_line(
            id: impl Into<gpui::ElementId>,
            name: &str,
            text: String,
            cx: &App,
        ) -> AnyElement {
            div()
                .id(id)
                .ui_observe_as(Facts::label(name.to_owned(), text.clone()))
                .px(px(space(SpaceStep::Sm, cx)))
                .pb(px(space(SpaceStep::Xs, cx)))
                .type_caption(cx)
                .text_color(cx.theme().muted_foreground)
                .child(text)
                .into_any_element()
        }
    }
    mod toggle {
        use crate::{
            design::{self, SpaceStep, space},
            kagan::{
                chat::{
                    chip::interactive_chip,
                    thread_option::{self, Ends},
                    view::ChatView,
                },
                controls::reported,
            },
            ui_registry::Facts,
        };
        use gpui::IntoElement as _;
        use gpui::{
            AnyElement, Context, ElementId, InteractiveElement as _, ParentElement as _, Role,
            SharedString, StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, div,
            px,
        };
        use kg_domain::ThreadOption;
        use kg_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, tooltip::Tooltip};
        pub(super) fn toggle_row(
            option: &ThreadOption,
            ends: &Ends<'_>,
            weak: &WeakEntity<ChatView>,
            window: &mut Window,
            cx: &mut Context<ChatView>,
        ) -> AnyElement {
            let value = thread_option::current(option);
            let (target, live) = if value.value == ends.on.value {
                (ends.off, true)
            } else {
                (ends.on, false)
            };
            let (target_value, option_id) = (target.value.clone(), option.id.clone());
            let focus = crate::design::tab_stop(
                window,
                cx,
                ElementId::Name(format!("chat-toggle-{}-switch", option.id).into()),
            );
            let weak = weak.clone();
            let label = SharedString::from(format!("{}: {}", option.name, value.name));
            let tip = format!(
                "{}. {}",
                thread_option::describe(option, &value),
                if live { "Turn it off." } else { "Turn it on." }
            );
            let muted = cx.theme().muted_foreground;
            let toggle = interactive_chip(
                ElementId::Name(format!("chat-toggle-{}-switch", option.id).into()),
                &focus,
                cx,
            )
            .rounded_full()
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            .on_click(move |_, _, cx| {
                crate::kagan::person::with_person_action(|action| {
                    thread_option::send(&weak, &option_id, &target_value, action, cx);
                });
            })
            .child(design::popover::switch(
                if live {
                    design::popover::Switch::On
                } else {
                    design::popover::Switch::Off
                },
                cx,
            ));
            h_flex()
                .id(format!("chat-toggle-row-{}", option.id))
                .min_h(px(design::ROW_ONE_LINE))
                .px(px(space(SpaceStep::Sm, cx)))
                .items_center()
                .gap(px(space(SpaceStep::Sm, cx)))
                .child(
                    Icon::new(thread_option::icon(option))
                        .xsmall()
                        .text_color(muted),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(option.name.clone()),
                )
                .child(reported(
                    format!("chat-toggle-{}", option.id),
                    Facts {
                        role: Role::Switch,
                        selected: Some(live),
                        value: Some(value.name.into()),
                        focus: Some(focus),
                        ..Facts::button(label)
                    },
                    toggle,
                ))
                .into_any_element()
        }
    }
    pub(super) use chip::model_chip;
    fn keeps(entry: &ModelEntry, needle: &str) -> bool {
        entry.provider_label.to_lowercase().contains(needle)
            || entry.provider.to_lowercase().contains(needle)
            || entry.value.is_none() && "default model".contains(needle)
            || entry.value.as_ref().is_some_and(|value| {
                value.name.to_lowercase().contains(needle)
                    || value
                        .description
                        .as_deref()
                        .is_some_and(|description| description.to_lowercase().contains(needle))
            })
    }
    fn keeps_for(active: &str) -> impl Fn(&ModelEntry, &str) -> bool + '_ {
        move |entry, needle| {
            if needle.is_empty() {
                entry.provider == active
            } else {
                keeps(entry, needle)
            }
        }
    }
    fn build_providers(
        stem: &str,
        label: &str,
        model: Option<&ThreadOption>,
        catalog: Option<&[ProviderCatalog]>,
    ) -> Vec<ProviderTab> {
        let mut tabs = Vec::new();
        if model.is_some() || !stem.is_empty() {
            tabs.push(ProviderTab {
                command: stem.into(),
                label: label.into(),
                current: true,
            });
        }
        if let Some(catalog) = catalog {
            for provider in catalog {
                if provider.command == stem {
                    continue;
                }
                tabs.push(ProviderTab {
                    command: provider.command.clone(),
                    label: provider.label.clone(),
                    current: false,
                });
            }
        }
        tabs
    }
    fn build_entries(
        stem: &str,
        label: &str,
        model: Option<&ThreadOption>,
        catalog: Option<&[ProviderCatalog]>,
    ) -> Vec<ModelEntry> {
        let mut entries = Vec::new();
        if let Some(model) = model {
            entries.extend(model.values.iter().map(|value| ModelEntry {
                provider: stem.into(),
                provider_label: label.into(),
                current_provider: true,
                value: Some(value.clone()),
            }));
        }
        if let Some(catalog) = catalog {
            for provider in catalog {
                if provider.command == stem {
                    continue;
                }
                if provider.models.is_empty() {
                    entries.push(ModelEntry {
                        provider: provider.command.clone(),
                        provider_label: provider.label.clone(),
                        current_provider: false,
                        value: None,
                    });
                } else {
                    entries.extend(provider.models.iter().map(|value| ModelEntry {
                        provider: provider.command.clone(),
                        provider_label: provider.label.clone(),
                        current_provider: false,
                        value: Some(value.clone()),
                    }));
                }
            }
        }
        entries
    }
    impl Menu {
        pub(super) fn new(
            options: &[ThreadOption],
            stem: String,
            label: String,
            catalog: Option<&[ProviderCatalog]>,
            handoff: Option<&Handoff>,
            window: &mut Window,
            cx: &mut Context<ChatView>,
        ) -> Self {
            let model = options.iter().find(|option| option.is(MODEL)).cloned();
            let providers = build_providers(&stem, &label, model.as_ref(), catalog);
            let active_provider = handoff
                .map(|h| h.provider.clone())
                .filter(|p| providers.iter().any(|tab| tab.command == *p))
                .unwrap_or_else(|| {
                    if model.is_some() {
                        stem.clone()
                    } else {
                        providers
                            .iter()
                            .find(|tab| !tab.current)
                            .map_or_else(|| stem.clone(), |tab| tab.command.clone())
                    }
                });
            let mut card = SearchCard::new(SEARCH, window, cx, |this, event, _, cx| {
                if matches!(event, InputEvent::Change)
                    && let Some(ActivePopover::Option(menu)) = &mut this.popover
                {
                    let active = menu.active_provider.clone();
                    menu.card.apply_query(keeps_for(&active), cx);
                    cx.notify();
                }
            });
            card.search.set_all(
                build_entries(&stem, &label, model.as_ref(), catalog),
                keeps_for(&active_provider),
            );
            if let Some(handoff) = handoff {
                card.search.cursor = card
                    .search
                    .matches
                    .iter()
                    .position(|entry| {
                        !entry.current_provider
                            && entry.provider == handoff.provider
                            && entry.value.as_ref().map(|value| value.value.clone())
                                == handoff.model.as_ref().map(|model| model.value.clone())
                    })
                    .unwrap_or(0);
            } else if let Some(model) = &model {
                card.search.cursor = card
                    .search
                    .matches
                    .iter()
                    .position(|entry| {
                        entry.current_provider
                            && entry
                                .value
                                .as_ref()
                                .is_some_and(|value| value.value == model.value)
                    })
                    .unwrap_or(0);
            }
            Self {
                model,
                card,
                stem,
                label,
                providers,
                active_provider,
            }
        }
    }
    impl ChatView {
        pub(super) fn open_option_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            let (stem, label) = crate::HostClient::global(cx)
                .thread(&self.thread, cx)
                .map_or_default(|thread| {
                    let stem = kg_domain::split_program(&thread.provider)
                        .map_or_else(|_| thread.provider.clone(), |(command, _)| command);
                    (stem, kg_domain::program_label(&thread.provider))
                });
            let menu = Menu::new(
                &self.transcript.options,
                stem,
                label,
                self.acp_catalog.as_deref(),
                self.handoff.as_ref(),
                window,
                cx,
            );
            if menu.model.is_some() || !menu.card.search.all.is_empty() {
                menu.card.reveal(1);
                menu.card.focus(window, cx);
            }
            self.popover = Some(ActivePopover::Option(menu));
            if self.catalog_task.is_none() {
                let sent = crate::kagan::dispatch::send(Op::Program(ProgramOp::AcpCatalog), cx);
                self.catalog_task = Some(cx.spawn_in(window, async move |this, cx| {
                    let result = sent.await;
                    _ = this.update_in(cx, |this, _, cx| {
                        this.catalog_task = None;
                        if let Ok(OpResult::AcpCatalog(catalog)) = result {
                            this.acp_catalog = Some(catalog);
                            this.merge_catalog(cx);
                        }
                    });
                }));
            }
            cx.notify();
        }
        fn select_provider_tab(
            &mut self,
            provider: String,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            let Some(ActivePopover::Option(menu)) = &mut self.popover else {
                return;
            };
            if menu.active_provider == provider && menu.card.search.query.is_empty() {
                return;
            }
            menu.active_provider = provider;
            if !menu.card.search.query.is_empty() {
                menu.card.search.query.clear();
                menu.card.input.update(cx, |input, cx| {
                    input.set_value("", window, cx);
                });
            }
            let active = menu.active_provider.clone();
            menu.card.search.filter(keeps_for(&active));
            if let Some(handoff) = &self.handoff
                && handoff.provider == active
            {
                menu.card.search.cursor = menu
                    .card
                    .search
                    .matches
                    .iter()
                    .position(|entry| {
                        !entry.current_provider
                            && entry.provider == handoff.provider
                            && entry.value.as_ref().map(|v| v.value.clone())
                                == handoff.model.as_ref().map(|m| m.value.clone())
                    })
                    .unwrap_or(0);
            } else if let Some(model) = &menu.model
                && active == menu.stem
            {
                menu.card.search.cursor = menu
                    .card
                    .search
                    .matches
                    .iter()
                    .position(|entry| {
                        entry.current_provider
                            && entry.value.as_ref().is_some_and(|v| v.value == model.value)
                    })
                    .unwrap_or(0);
            }
            menu.card.scroll.scroll_to_item(menu.card.search.cursor);
            menu.card.focus(window, cx);
            cx.notify();
        }
        fn merge_catalog(&mut self, cx: &mut Context<Self>) {
            let Some(ActivePopover::Option(menu)) = &mut self.popover else {
                return;
            };
            let selected = menu.card.search.selected().cloned();
            menu.providers = build_providers(
                &menu.stem,
                &menu.label,
                menu.model.as_ref(),
                self.acp_catalog.as_deref(),
            );
            if !menu
                .providers
                .iter()
                .any(|tab| tab.command == menu.active_provider)
                || (menu.active_provider == menu.stem && menu.model.is_none())
            {
                if let Some(handoff) = &self.handoff
                    && menu
                        .providers
                        .iter()
                        .any(|tab| tab.command == handoff.provider)
                {
                    menu.active_provider = handoff.provider.clone();
                } else if menu.model.is_none()
                    && let Some(first) = menu.providers.iter().find(|tab| !tab.current)
                {
                    menu.active_provider = first.command.clone();
                }
            }
            let active = menu.active_provider.clone();
            menu.card.search.set_all(
                build_entries(
                    &menu.stem,
                    &menu.label,
                    menu.model.as_ref(),
                    self.acp_catalog.as_deref(),
                ),
                keeps_for(&active),
            );
            if let Some(selected) = selected
                && let Some(at) = menu
                    .card
                    .search
                    .matches
                    .iter()
                    .position(|entry| *entry == selected)
            {
                menu.card.search.cursor = at;
            }
            cx.notify();
        }
        pub(super) fn close_option_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            if matches!(self.popover, Some(ActivePopover::Option(_))) {
                self.popover = None;
            }
            window.focus(&self.prompt.read(cx).focus_handle(cx), cx);
            cx.notify();
        }
        pub(super) fn option_menu_step(&mut self, step: isize, cx: &mut Context<Self>) {
            if let Some(ActivePopover::Option(menu)) = &mut self.popover {
                menu.card.step(step);
                cx.notify();
            }
        }
        pub(super) fn option_menu_pick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            let Some(ActivePopover::Option(_)) = &self.popover else {
                return;
            };
            let Some(entry) = self.popover.as_ref().and_then(|popover| match popover {
                ActivePopover::Option(menu) => menu.card.search.selected().cloned(),
                _ => None,
            }) else {
                return;
            };
            self.pick_entry(entry, window, cx);
        }
        pub(super) fn pick_entry(
            &mut self,
            entry: ModelEntry,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            if entry.current_provider {
                let Some(value) = entry.value else {
                    return;
                };
                let option = match &self.popover {
                    Some(ActivePopover::Option(menu)) => {
                        menu.model.as_ref().map(|model| model.id.clone())
                    }
                    _ => None,
                };
                let changed = self
                    .transcript
                    .options
                    .iter()
                    .find(|known| Some(&known.id) == option.as_ref())
                    .is_none_or(|known| known.value != value.value);
                let (option, value) = (option.unwrap_or_else(|| MODEL.into()), value.value);
                let live = self.running(cx);
                self.close_option_menu(window, cx);
                if self.handoff.is_some() {
                    self.exit_handoff(window, cx);
                }
                if changed && live {
                    self.choose(option, value, None, cx);
                }
                return;
            }
            self.enter_handoff(
                entry.provider,
                entry.provider_label,
                entry.value,
                window,
                cx,
            );
        }
    }
}
mod picker {
    use super::draft;
    use crate::kagan::chat::picker::state::{Choice, Files, Kind, Line, Picker, Trigger};
    use crate::kagan::chat::view::{ActivePopover, ChatView};
    use crate::kagan::search::Search;
    use gpui::{App, Context, Focusable as _, ScrollStrategy, UniformListScrollHandle, Window};
    use kg_kit::icons::IconName;
    use std::collections::BTreeSet;
    use std::ops::Range;
    mod rows {
        use crate::design::{
            self, SpaceStep, control_height, geometry::composer as geo, radius, space,
        };
        use crate::kagan::chat::picker::state::{Choice, Kind, Line, Picker, Trigger};
        use crate::kagan::chat::view::ChatView;
        use crate::theme::TypeScale as _;
        use crate::ui_observe::UiObserveExt as _;
        use crate::ui_registry::Facts;
        use gpui::prelude::FluentBuilder as _;
        use gpui::{
            AnyElement, App, Context, FontWeight, InteractiveElement as _, IntoElement,
            ParentElement as _, Role, SharedString, StatefulInteractiveElement as _, Styled as _,
            WeakEntity, div, px, uniform_list,
        };
        use kg_kit::component::ActiveTheme as _;
        use kg_kit::component::tooltip::Tooltip;
        use kg_kit::component::{Icon, Sizable as _, h_flex};
        const SHOWN: usize = geo::PICKER_ROWS as usize;
        const NO_COMMAND: &str = "No command matches.";
        const NO_FILE: &str = "No file matches.";
        pub(crate) fn card(
            view: &ChatView,
            weak: &WeakEntity<ChatView>,
            cx: &mut Context<ChatView>,
        ) -> Option<AnyElement> {
            let picker = view.picker()?;
            let count = (!picker.search.query.is_empty() || picker.lines.len() > SHOWN)
                .then(|| count(picker, cx));
            let body = if picker.lines.is_empty() {
                let text = match picker.trigger {
                    Trigger::Command if picker.search.all.is_empty() => {
                        "This agent offers no commands."
                    }
                    Trigger::Command => NO_COMMAND,
                    Trigger::File => NO_FILE,
                };
                design::popover::empty_row("chat-picker-empty", text, text.to_owned(), cx)
            } else {
                let rows = weak.clone();
                uniform_list(
                    "chat-picker-list",
                    picker.lines.len(),
                    move |range, _window, cx| {
                        range
                            .filter_map(|index| {
                                let (line, choice, selected) = rows
                                    .read_with(cx, |view, _| view.picker_line(index))
                                    .ok()??;
                                Some(match (line, choice) {
                                    (Line::Header(group), _) => header(group, cx),
                                    (Line::Note(text), _) => note(text, cx),
                                    (Line::Row(index), Some(choice)) => {
                                        row(&choice, selected, index, &rows, cx)
                                    }
                                    (Line::Row(_), None) => return None,
                                })
                            })
                            .collect::<Vec<AnyElement>>()
                    },
                )
                .flex_none()
                .h(px((f32::from(
                    u16::try_from(picker.lines.len()).unwrap_or(u16::MAX),
                ) * geo::PICKER_ROW)
                    .min(geo::PICKER_LIST)))
                .track_scroll(&picker.scroll)
                .into_any_element()
            };
            let mut children = Vec::new();
            children.extend(count);
            children.push(body);
            Some(crate::kagan::chat::option_menu::state::overlay(
                "chat-picker-overlay",
                cx,
                children,
            ))
        }
        fn count(picker: &Picker, cx: &App) -> AnyElement {
            let text = if picker.search.query.is_empty() {
                let shown = picker
                    .lines
                    .iter()
                    .take(SHOWN)
                    .filter(|l| matches!(l, Line::Row(_)))
                    .count();
                let noun = if matches!(picker.trigger, Trigger::Command) {
                    "commands"
                } else {
                    "mentions"
                };
                format!("{} {noun}, {shown} shown", picker.search.all.len())
            } else {
                format!(
                    "{} of {}",
                    picker.search.matches.len(),
                    picker.search.all.len()
                )
            };
            crate::kagan::chat::option_menu::state::count_line(
                "chat-picker-count",
                "Count",
                text,
                cx,
            )
        }
        fn note(text: &'static str, cx: &App) -> AnyElement {
            div()
                .id("chat-picker-empty")
                .ui_observe_as(Facts::label(text.to_owned(), text.to_owned()))
                .h(px(geo::PICKER_ROW))
                .w_full()
                .px(px(space(SpaceStep::Sm, cx)))
                .flex()
                .items_center()
                .type_caption(cx)
                .text_color(cx.theme().muted_foreground)
                .child(text)
                .into_any_element()
        }
        fn header(group: &'static str, cx: &App) -> AnyElement {
            div()
                .id(gpui::ElementId::Name(
                    format!("chat-picker-group-{}", group.to_lowercase()).into(),
                ))
                .ui_observe_as(Facts::label(group.to_owned(), group.to_owned()))
                .h(px(geo::PICKER_ROW))
                .w_full()
                .px(px(space(SpaceStep::Sm, cx)))
                .flex()
                .items_center()
                .type_caption(cx)
                .font_weight(FontWeight::MEDIUM)
                .text_color(cx.theme().muted_foreground)
                .child(group)
                .into_any_element()
        }
        fn row(
            choice: &Choice,
            selected: bool,
            index: usize,
            weak: &WeakEntity<ChatView>,
            cx: &mut App,
        ) -> AnyElement {
            let (_, icon, prefix) = choice.kind.spec();
            let muted = cx.theme().muted_foreground;
            let label = SharedString::from(choice.label.clone());
            let mut tip = choice.label.clone();
            for part in [&choice.detail, &choice.hint].into_iter().flatten() {
                tip.push_str(" · ");
                tip.push_str(part);
            }
            let clicked = weak.clone();
            let observed = choice.label.clone();
            let name = choice.label.clone();
            div()
                .id(gpui::ElementId::Name(
                    format!("chat-{prefix}-row-{}", choice.key).into(),
                ))
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .h(px(geo::PICKER_ROW))
                .w_full()
                .overflow_hidden()
                .px(px(space(SpaceStep::Sm, cx)))
                .flex()
                .items_center()
                .gap(px(space(SpaceStep::Sm, cx)))
                .when(selected, |row| row.bg(cx.theme().sidebar_accent))
                .when(!selected, |row| {
                    row.hover(|row| row.bg(cx.theme().list_hover))
                })
                .on_click(move |_, window, cx| {
                    _ = clicked.update(cx, |this, cx| this.pick_index(index, window, cx));
                })
                .child(Icon::new(icon).xsmall().text_color(muted))
                .child(
                    div()
                        .id(gpui::ElementId::Name(
                            format!("chat-{prefix}-name-{}", choice.key).into(),
                        ))
                        .ui_observe_as(Facts::label(name.clone(), name))
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .font_weight(FontWeight::MEDIUM)
                        .child(label),
                )
                .children(choice.detail.clone().map(|detail| {
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .type_caption(cx)
                        .text_color(muted)
                        .child(detail)
                }))
                .when(choice.detail.is_none(), |row| row.child(div().flex_1()))
                .children(
                    choice
                        .badge
                        .map(|t| kind_badge(choice.kind, &choice.key, t, selected, cx)),
                )
                .children(choice.hint.clone().map(|hint| {
                    div()
                        .id(gpui::ElementId::Name(
                            format!("chat-{prefix}-hint-{}", choice.key).into(),
                        ))
                        .ui_observe_as(Facts::label(hint.clone(), hint.clone()))
                        .max_w(px(geo::PICKER_HINT))
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .type_caption(cx)
                        .text_color(muted)
                        .child(hint)
                }))
                .children(selected.then(|| {
                    design::choice::check(format!("chat-{prefix}-check-{}", choice.key), cx)
                }))
                .ui_observe_as(Facts {
                    role: Role::MenuItem,
                    selected: Some(selected),
                    ..Facts::button(observed)
                })
                .into_any_element()
        }
        fn kind_badge(
            kind: Kind,
            key: &str,
            text: &'static str,
            selected: bool,
            cx: &App,
        ) -> AnyElement {
            h_flex()
                .id(gpui::ElementId::Name(
                    format!("chat-{}-badge-{key}", kind.spec().2).into(),
                ))
                .ui_observe_as(Facts::label(text.to_owned(), text.to_owned()))
                .flex_none()
                .items_center()
                .h(px(control_height(cx)))
                .px(px(space(SpaceStep::Sm, cx)))
                .rounded(px(radius(cx)))
                .bg(if selected {
                    cx.theme().background
                } else {
                    cx.theme().secondary
                })
                .type_caption(cx)
                .text_color(cx.theme().muted_foreground)
                .child(text)
                .into_any_element()
        }
    }
    pub(super) use rows::card;
    impl Files {
        fn list(&self) -> &[String] {
            match self {
                Self::Loaded(files) => files,
                _ => &[],
            }
        }
    }
    impl Trigger {
        fn of(ch: char) -> Option<Self> {
            match ch {
                '/' => Some(Self::Command),
                '@' => Some(Self::File),
                _ => None,
            }
        }
        fn note(self, files: &Files) -> Option<&'static str> {
            match (self, files) {
                (Self::Command, _) => None,
                (Self::File, Files::Idle | Files::Loading { .. }) => Some("Reading files…"),
                (Self::File, Files::Loaded(files)) => {
                    files.is_empty().then_some("No files git lists here.")
                }
            }
        }
    }
    impl Kind {
        fn spec(self) -> (&'static str, IconName, &'static str) {
            match self {
                Self::Command => ("Commands", IconName::Command, "command"),
                Self::Thread => ("Threads", IconName::MessagesSquare, "thread"),
                Self::Project => ("Projects", IconName::Boxes, "project"),
                Self::Folder => ("Folders", IconName::Folder, "folder"),
                Self::File => ("Files", IconName::FileText, "file"),
            }
        }
    }
    impl Choice {
        fn simple(kind: Kind, key: String, insert: String) -> Self {
            Self {
                kind,
                label: key.clone(),
                key,
                detail: None,
                badge: None,
                insert,
                hint: None,
            }
        }
    }
    fn keeps(choice: &Choice, needle: &str) -> bool {
        if needle.is_empty() {
            return true;
        }
        let detail = choice
            .detail
            .as_deref()
            .is_some_and(|detail| detail.to_lowercase().contains(needle));
        match choice.kind {
            Kind::Command => fuzzy(&choice.key.to_lowercase(), needle) || detail,
            _ => choice.label.to_lowercase().contains(needle) || detail,
        }
    }
    fn fuzzy(name: &str, needle: &str) -> bool {
        let mut letters = name.chars();
        needle.chars().all(|want| letters.any(|have| have == want))
    }
    pub(super) fn token(text: &str, caret: usize) -> Option<(Trigger, Range<usize>, &str)> {
        let caret = caret.min(text.len());
        let start = text[..caret]
            .char_indices()
            .rev()
            .find(|(_, ch)| ch.is_whitespace())
            .map_or(0, |(index, ch)| index + ch.len_utf8());
        let trigger = Trigger::of(text[start..].chars().next()?)?;
        let end = text[start..]
            .char_indices()
            .find(|(_, ch)| ch.is_whitespace())
            .map_or(text.len(), |(index, _)| start + index);
        Some((trigger, start..end, text.get(start + 1..caret)?))
    }
    impl Picker {
        fn new(
            trigger: Trigger,
            choices: Vec<Choice>,
            query: &str,
            note: Option<&'static str>,
        ) -> Self {
            let mut search = Search::default();
            search.set_all(choices, keeps);
            search.search(query, keeps);
            let mut picker = Self {
                trigger,
                search,
                lines: Vec::new(),
                scroll: UniformListScrollHandle::default(),
                note,
            };
            picker.relist();
            picker
        }
        fn relist(&mut self) {
            self.lines.clear();
            let mut group = None;
            for (index, choice) in self.search.matches.iter().enumerate() {
                let group_name = choice.kind.spec().0;
                if group != Some(group_name) {
                    group = Some(group_name);
                    self.lines.push(Line::Header(group_name));
                }
                self.lines.push(Line::Row(index));
            }
            self.lines.extend(self.note.map(Line::Note));
            self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        }
        fn query(&mut self, query: &str) {
            if query != self.search.query {
                self.search.search(query, keeps);
                self.relist();
            }
        }
        fn line_of_cursor(&self) -> usize {
            self.lines
                .iter()
                .position(|line| matches!(line, Line::Row(index) if *index == self.search.cursor))
                .unwrap_or(0)
        }
    }
    impl ChatView {
        pub(super) fn track_picker(&mut self, cx: &mut Context<Self>) {
            let (text, caret) = {
                let prompt = self.prompt.read(cx);
                (prompt.value().to_string(), prompt.cursor())
            };
            let Some((trigger, range, query)) = token(&text, caret) else {
                if self.picker().is_some() {
                    self.popover = None;
                    cx.notify();
                }
                self.dismissed = None;
                return;
            };
            if self.dismissed.as_deref() == Some(&text[range]) {
                if self.picker().is_some() {
                    self.popover = None;
                    cx.notify();
                }
                return;
            }
            self.dismissed = None;
            match self.picker_mut() {
                Some(picker) if picker.trigger == trigger => {
                    picker.query(query);
                    cx.notify();
                }
                _ => self.open_picker(trigger, query, cx),
            }
        }
        pub(super) fn sync_folder(&mut self, cx: &mut Context<Self>) {
            let key = crate::kagan::ThreadKey::of(self.thread.clone(), cx);
            if self.folder_key == key {
                return;
            }
            self.folder_key = key;
            self.files = Files::Idle;
            self.file_folders.clear();
            if matches!(self.popover, Some(ActivePopover::Project(_))) {
                self.popover = None;
            }
            let file_picker = self
                .picker()
                .is_some_and(|picker| picker.trigger == Trigger::File);
            if file_picker {
                self.load_files(cx);
            }
        }
        pub(super) fn refresh_commands(&mut self) {
            if self
                .picker()
                .is_none_or(|picker| picker.trigger != Trigger::Command)
            {
                return;
            }
            let choices = self.command_choices();
            if let Some(picker) = self.picker_mut() {
                picker.search.set_all(choices, keeps);
                picker.relist();
            }
        }
        pub(super) fn command_hint(&self, prompt: &str) -> Option<&str> {
            let (name, hint) = self.command_hint.as_ref()?;
            let command = format!("/{name}");
            let leads = prompt.trim_start().strip_prefix(&command)?;
            (leads.is_empty() || leads.starts_with(char::is_whitespace)).then_some(hint)
        }
        fn open_picker(&mut self, trigger: Trigger, query: &str, cx: &mut Context<Self>) {
            let choices = match trigger {
                Trigger::Command => self.command_choices(),
                Trigger::File => self.mention_choices(cx),
            };
            let note = trigger.note(&self.files);
            self.popover = Some(ActivePopover::Picker(Picker::new(
                trigger, choices, query, note,
            )));
            if trigger == Trigger::File && matches!(self.files, Files::Idle) {
                self.load_files(cx);
            }
            cx.notify();
        }
        fn command_choices(&self) -> Vec<Choice> {
            self.transcript
                .commands
                .iter()
                .map(|c| Choice {
                    detail: (!c.description.is_empty()).then(|| c.description.clone()),
                    hint: c.hint.clone(),
                    label: format!("/{}", c.name),
                    ..Choice::simple(Kind::Command, c.name.clone(), format!("/{}", c.name))
                })
                .collect()
        }
        fn mention_choices(&self, cx: &App) -> Vec<Choice> {
            let client = crate::HostClient::global(cx);
            let sidebar = client.sidebar(cx);
            let project_id = client
                .thread(&self.thread, cx)
                .map(|thread| thread.project_id);
            let mut choices = Vec::new();
            let mut threads: Vec<&kg_domain::Thread> = sidebar
                .threads
                .iter()
                .filter(|t| Some(&t.project_id) == project_id.as_ref() && t.id != self.thread)
                .collect();
            threads.sort_by_key(|t| t.parent_thread_id.is_none());
            for thread in threads {
                let project = sidebar
                    .projects
                    .iter()
                    .find(|p| p.id == thread.project_id)
                    .map(|p| p.name.clone());
                choices.push(Choice {
                    kind: Kind::Thread,
                    key: thread.id.0.clone(),
                    label: thread.title.clone(),
                    detail: project,
                    badge: thread.parent_thread_id.is_some().then_some("child thread"),
                    insert: format!("@thread:{}", thread.id.0),
                    hint: None,
                });
            }
            choices.extend(sidebar.projects.iter().map(|p| Choice {
                label: p.name.clone(),
                ..Choice::simple(
                    Kind::Project,
                    p.id.0.clone(),
                    format!("@project:{}", p.id.0),
                )
            }));
            let files = self.files.list();
            choices.extend(self.file_folders.iter().cloned().map(|folder| {
                let ins = mention(&folder);
                Choice::simple(Kind::Folder, folder, ins)
            }));
            choices.extend(
                files
                    .iter()
                    .map(|p| Choice::simple(Kind::File, p.clone(), mention(p))),
            );
            choices
        }
        pub(super) fn load_files(&mut self, cx: &mut Context<Self>) {
            if !matches!(self.files, Files::Idle) {
                return;
            }
            let op = kg_domain::Op::Thread(kg_domain::ThreadOp::Files {
                id: self.thread.clone(),
            });
            let read = crate::kagan::dispatch::send(op, cx);
            let key = self.folder_key.clone();
            self.files = Files::Loading {
                _task: cx.spawn(async move |this, cx| {
                    let files: Vec<String> = match read.await {
                        Ok(kg_domain::OpResult::Files(files)) => files
                            .into_iter()
                            .map(|path| path.to_string_lossy().into_owned())
                            .collect(),
                        _ => Vec::new(),
                    };
                    _ = this.update(cx, |this, cx| {
                        if this.folder_key != key {
                            return;
                        }
                        this.file_folders = folders_of(&files);
                        this.files = Files::Loaded(files);
                        let choices = this.mention_choices(cx);
                        let note = Trigger::File.note(&this.files);
                        if let Some(picker) = this
                            .picker_mut()
                            .filter(|picker| picker.trigger == Trigger::File)
                        {
                            picker.note = note;
                            picker.search.set_all(choices, keeps);
                            picker.relist();
                        }
                        cx.notify();
                    });
                }),
            };
        }
        pub(super) fn close_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            if self.picker().is_none() {
                return;
            }
            self.popover = None;
            let text = self.prompt.read(cx).value().to_string();
            let caret = self.prompt.read(cx).cursor();
            if let Some((_, range, _)) = token(&text, caret) {
                self.dismissed = Some(text[range].to_owned());
            }
            self.sync_placeholder(window, cx);
            cx.notify();
        }
        pub(super) fn picker_key(
            &mut self,
            keystroke: &gpui::Keystroke,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) -> bool {
            let open = self
                .picker()
                .is_some_and(|_| self.prompt.read(cx).focus_handle(cx).is_focused(window));
            if !open {
                return false;
            }
            match keystroke.key.as_str() {
                "up" | "down" => {
                    let step = if keystroke.key == "up" { -1 } else { 1 };
                    if let Some(picker) = self.picker_mut() {
                        picker.search.move_by(step);
                        picker
                            .scroll
                            .scroll_to_item(picker.line_of_cursor(), ScrollStrategy::Nearest);
                    }
                    cx.notify();
                }
                "enter" | "tab" => {
                    if self
                        .picker()
                        .is_some_and(|picker| picker.search.selected().is_none())
                    {
                        self.close_picker(window, cx);
                        return false;
                    }
                    self.pick_picker(window, cx);
                }
                "escape" => self.close_picker(window, cx),
                _ => return false,
            }
            true
        }
        pub(super) fn pick_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            let Some(choice) = self
                .picker()
                .and_then(|picker| picker.search.selected().cloned())
            else {
                return;
            };
            self.insert_choice(choice, window, cx);
        }
        pub(super) fn pick_index(
            &mut self,
            index: usize,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            if let Some(picker) = self.picker_mut() {
                picker.search.cursor = index;
            }
            self.pick_picker(window, cx);
        }
        fn insert_choice(&mut self, choice: Choice, window: &mut Window, cx: &mut Context<Self>) {
            if choice.kind == Kind::Thread {
                if self.picker().is_some() {
                    self.popover = None;
                }
                let text = self.prompt.read(cx).value().to_string();
                let caret = self.prompt.read(cx).cursor();
                let range = token(&text, caret).map(|(_, range, _)| range);
                if let Some(range) = range {
                    let mut next = String::with_capacity(text.len());
                    next.push_str(&text[..range.start]);
                    let mut after = &text[range.end..];
                    if text[..range.start].ends_with(|c: char| c.is_whitespace())
                        && let Some(rest) = after.strip_prefix(|c: char| c.is_whitespace())
                    {
                        after = rest;
                    }
                    next.push_str(after);
                    let caret = range.start.min(next.len());
                    self.prompt.update(cx, |prompt, cx| {
                        prompt.set_value(next.clone(), window, cx);
                        prompt.set_selected_range(caret..caret, cx);
                    });
                    draft::text(&self.thread, next, cx);
                } else {
                    draft::text(&self.thread, text, cx);
                }
                self.push_thread_ref(kg_domain::ThreadId(choice.key.clone()), cx);
                window.focus(&self.prompt.read(cx).focus_handle(cx), cx);
                self.command_hint = None;
                self.dismissed = None;
                self.sync_placeholder(window, cx);
                cx.notify();
                return;
            }
            if self.picker().is_some() {
                self.popover = None;
            }
            let text = self.prompt.read(cx).value().to_string();
            let caret = self.prompt.read(cx).cursor();
            let Some((_, range, _)) = token(&text, caret) else {
                return;
            };
            let space = !text[range.end..]
                .chars()
                .next()
                .is_some_and(char::is_whitespace);
            let mut next = String::with_capacity(text.len() + choice.insert.len() + 1);
            next.push_str(&text[..range.start]);
            next.push_str(&choice.insert);
            if space {
                next.push(' ');
            }
            next.push_str(&text[range.end..]);
            let caret = range.start + choice.insert.len() + usize::from(space);
            self.prompt.update(cx, |prompt, cx| {
                prompt.set_value(next.clone(), window, cx);
                prompt.set_selected_range(caret..caret, cx);
            });
            window.focus(&self.prompt.read(cx).focus_handle(cx), cx);
            draft::text(&self.thread, next, cx);
            self.command_hint = choice.hint.map(|hint| (choice.key, hint));
            self.dismissed = None;
            self.sync_placeholder(window, cx);
            cx.notify();
        }
        pub(super) fn picker_line(&self, index: usize) -> Option<(Line, Option<Choice>, bool)> {
            let picker = self.picker()?;
            match *picker.lines.get(index)? {
                Line::Header(group) => Some((Line::Header(group), None, false)),
                Line::Note(text) => Some((Line::Note(text), None, false)),
                Line::Row(row) => {
                    let choice = picker.search.matches.get(row)?.clone();
                    Some((Line::Row(row), Some(choice), picker.search.cursor == row))
                }
            }
        }
    }
    fn mention(path: &str) -> String {
        if path.chars().any(char::is_whitespace) {
            format!("@\"{path}\"")
        } else {
            format!("@{path}")
        }
    }
    fn folders_of(files: &[String]) -> Vec<String> {
        let mut folders = BTreeSet::new();
        for path in files {
            let mut rest = path.as_str();
            while let Some((folder, _)) = rest.rsplit_once('/') {
                folders.insert(format!("{folder}/"));
                rest = folder;
            }
        }
        folders.into_iter().collect()
    }
    pub(super) mod state {
        use crate::kagan::search::Search;
        use gpui::UniformListScrollHandle;
        pub(in crate::kagan::chat) enum Files {
            Idle,
            Loading { _task: gpui::Task<()> },
            Loaded(Vec<String>),
        }
        #[derive(Clone, Copy, PartialEq, Eq)]
        pub(in crate::kagan::chat) enum Trigger {
            Command,
            File,
        }
        #[derive(Clone, Copy, PartialEq, Eq)]
        pub(in crate::kagan::chat) enum Kind {
            Command,
            Thread,
            Project,
            Folder,
            File,
        }
        #[derive(Clone)]
        pub(in crate::kagan::chat) struct Choice {
            pub(super) kind: Kind,
            pub(super) key: String,
            pub(super) label: String,
            pub(super) detail: Option<String>,
            pub(super) badge: Option<&'static str>,
            pub(super) insert: String,
            pub(super) hint: Option<String>,
        }
        #[derive(Clone, Copy)]
        pub(in crate::kagan::chat) enum Line {
            Header(&'static str),
            Row(usize),
            Note(&'static str),
        }
        pub(in crate::kagan::chat) struct Picker {
            pub(in crate::kagan::chat) trigger: Trigger,
            pub(in crate::kagan::chat) search: Search<Choice>,
            pub(in crate::kagan::chat) lines: Vec<Line>,
            pub(in crate::kagan::chat) scroll: UniformListScrollHandle,
            pub(in crate::kagan::chat) note: Option<&'static str>,
        }
    }
    #[cfg(test)]
    mod tests;
}
pub(crate) mod project {
    use crate::design::popover::PopoverTrigger;
    use crate::design::{self, SpaceStep, geometry::composer as geo, space};
    use crate::kagan::actions::AddProject;
    use crate::kagan::chat::chip::interactive_chip;
    use crate::kagan::chat::view::{ActivePopover, ChatRequest, ChatView};
    use crate::kagan::controls::reported;
    use crate::kagan::project_picker;
    use crate::theme::TypeScale as _;
    use crate::ui_observe::UiObserveExt as _;
    use crate::ui_registry::Facts;
    use gpui::{
        Anchor, AnyElement, App, Context, Focusable as _, InteractiveElement as _, IntoElement,
        ParentElement as _, StatefulInteractiveElement as _, Styled as _, Window, div, px,
    };
    use kg_domain::ProjectId;
    use kg_kit::component::ActiveTheme as _;
    use kg_kit::component::popover::Popover;
    use kg_kit::component::tooltip::Tooltip;
    use kg_kit::component::{Icon, Sizable as _, h_flex};
    use kg_kit::icons::IconName;
    pub(super) fn chip(
        view: &mut ChatView,
        window: &mut Window,
        cx: &mut Context<ChatView>,
    ) -> Option<AnyElement> {
        let client = crate::HostClient::global(cx);
        let thread = client.thread(view.thread(), cx)?;
        let project_id = thread.project_id;
        let archived = thread.archived_at.is_some();
        let projects: Vec<kg_domain::Project> = client.sidebar(cx).projects;
        let suffixes = crate::kagan::sidebar::parent_suffixes(&projects);
        let name = crate::kagan::sidebar::project_name(&projects, &suffixes, &project_id);
        let path = projects
            .iter()
            .find(|project| project.id == project_id)
            .map_or_else(String::new, |project| project.path.display().to_string());
        let tip = if path.is_empty() {
            name.clone()
        } else {
            format!("{name}\n{path}")
        };
        let personal = project_id == ProjectId::personal();
        let icon = if personal {
            IconName::User
        } else {
            IconName::Boxes
        };
        let label = name.clone();
        let focus = crate::design::tab_stop(window, cx, "chat-project-focus");
        view.project_focus = Some(focus);
        if archived {
            return Some(archived_chip(&name, &tip, icon, &label, cx));
        }
        Some(open_chip(view, &name, &tip, icon, label, window, cx))
    }
    fn chip_contents(icon: IconName, name: &str, cx: &App) -> [AnyElement; 3] {
        let muted = cx.theme().muted_foreground;
        [
            Icon::new(icon)
                .xsmall()
                .text_color(muted)
                .into_any_element(),
            div()
                .min_w_0()
                .max_w(px(geo::PROJECT_CHIP_MAX))
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .type_caption(cx)
                .child(name.to_owned())
                .into_any_element(),
            Icon::new(IconName::ChevronDown)
                .xsmall()
                .text_color(muted)
                .into_any_element(),
        ]
    }
    fn archived_chip(
        name: &str,
        tip: &str,
        icon: IconName,
        label: &str,
        cx: &mut Context<ChatView>,
    ) -> AnyElement {
        let tip = tip.to_owned();
        let chip = h_flex()
            .id("chat-project-chip")
            .h(px(crate::theme::control_height(cx)))
            .px(px(space(SpaceStep::Sm, cx)))
            .gap(px(space(SpaceStep::Xs, cx)))
            .rounded(px(crate::theme::radius(cx)))
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            .children(chip_contents(icon, name, cx));
        reported(
            "chat-project",
            Facts {
                disabled: true,
                ..Facts::button(label.to_owned())
            },
            chip,
        )
        .into_any_element()
    }
    fn open_chip(
        view: &ChatView,
        name: &str,
        tip: &str,
        icon: IconName,
        label: String,
        window: &mut Window,
        cx: &mut Context<ChatView>,
    ) -> AnyElement {
        let Some(focus) = view.project_focus.clone() else {
            return div().into_any_element();
        };
        let tip = tip.to_owned();
        let button = interactive_chip("chat-project-chip-button", &focus, cx)
            .h(px(crate::theme::control_height(cx)))
            .px(px(space(SpaceStep::Sm, cx)))
            .gap(px(space(SpaceStep::Xs, cx)))
            .rounded(px(crate::theme::radius(cx)))
            .hover(|chip| chip.bg(cx.theme().list_hover))
            .cursor_pointer()
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    this.toggle_project(window, cx);
                    cx.stop_propagation();
                }
            }))
            .children(chip_contents(icon, name, cx));
        let opened = cx.weak_entity();
        let closed = cx.weak_entity();
        let escaped = cx.weak_entity();
        let content = cx.weak_entity();
        let boundary = crate::kagan::chat::option_menu::state::place(
            window,
            view.frame_bounds.bounds("chat-column"),
        );
        let open = matches!(view.popover, Some(ActivePopover::Project(_)));
        reported(
            "chat-project",
            Facts {
                focus: Some(focus),
                ..Facts::button(label)
            },
            div()
                .capture_key_down(move |event: &gpui::KeyDownEvent, window, cx| {
                    if open && event.keystroke.key == "escape" {
                        _ = escaped.update(cx, |this, cx| this.close_project_to_chip(window, cx));
                        cx.stop_propagation();
                    }
                })
                .child(
                    Popover::new("chat-project-popover")
                        .anchor(Anchor::BottomLeft)
                        .boundary(boundary)
                        .appearance(false)
                        .open(open)
                        .on_open_change(move |open, window, cx| {
                            if *open {
                                _ = opened.update(cx, |this, cx| this.open_project(window, cx));
                            } else {
                                _ = closed.update(cx, |this, cx| this.close_project(window, cx));
                            }
                        })
                        .trigger(PopoverTrigger(button))
                        .content(move |_, window, cx| {
                            content
                                .update(cx, |this, cx| match &this.popover {
                                    Some(ActivePopover::Project(picker)) => {
                                        Some(card(picker, &content, window, cx))
                                    }
                                    _ => None,
                                })
                                .ok()
                                .flatten()
                                .unwrap_or_else(|| div().into_any_element())
                        }),
                ),
        )
        .into_any_element()
    }
    fn card(
        picker: &project_picker::ProjectPicker,
        weak: &gpui::WeakEntity<ChatView>,
        window: &mut Window,
        cx: &mut Context<ChatView>,
    ) -> AnyElement {
        let rows = rows(picker, weak, cx);
        let footer_index = picker.footer_index();
        let footer_selected = picker.is_footer();
        let footer_weak = weak.clone();
        let footer = project_picker::add_footer(
            "chat-project",
            footer_selected,
            cx,
            move |_, window, cx| {
                _ = footer_weak.update(cx, |this, cx| {
                    this.project_pick_at(footer_index, window, cx);
                });
            },
        );
        design::popover::card(
            "chat-project-popover",
            design::popover::Width::At(design::popover::NARROW),
            cx,
        )
        .ui_container()
        .gap(px(crate::theme::space(crate::theme::SpaceStep::Sm, cx)))
        .capture_key_down(
            cx.listener(move |this, event: &gpui::KeyDownEvent, window, cx| {
                use crate::kagan::search::CardAction;
                match CardAction::from_key(event.keystroke.key.as_str()) {
                    Some(CardAction::Step(delta)) => this.project_step(delta, cx),
                    Some(CardAction::Pick) => this.project_pick(window, cx),
                    Some(CardAction::Close) => this.close_project_to_chip(window, cx),
                    _ => return,
                }
                cx.stop_propagation();
            }),
        )
        .on_mouse_down_out(cx.listener(move |this, _, window, cx| this.close_project(window, cx)))
        .child(project_picker::search_field(&picker.card.input, window, cx))
        .child(rows)
        .child(footer)
        .into_any_element()
    }
    fn rows(
        picker: &project_picker::ProjectPicker,
        weak: &gpui::WeakEntity<ChatView>,
        cx: &mut Context<ChatView>,
    ) -> AnyElement {
        let cursor = picker.card.search.cursor;
        let mut list: Vec<AnyElement> = picker
            .card
            .search
            .matches
            .iter()
            .enumerate()
            .map(|(index, _)| {
                let row_weak = weak.clone();
                project_picker::project_row(
                    "chat-project",
                    index,
                    picker,
                    index == cursor,
                    cx,
                    move |_, window, cx| {
                        _ = row_weak.update(cx, |this, cx| {
                            this.project_pick_at(index, window, cx);
                        });
                    },
                )
                .into_any_element()
            })
            .collect();
        if list.is_empty() {
            list = vec![design::popover::empty_row(
                "chat-project-empty",
                "Projects",
                project_picker::empty_text(&picker.card.search.query),
                cx,
            )];
        }
        project_picker::scrolled_list("chat-project-rows", picker, list, cx)
    }
    impl ChatView {
        pub(super) fn toggle_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            if matches!(self.popover, Some(ActivePopover::Project(_))) {
                self.close_project(window, cx);
                return;
            }
            self.open_project(window, cx);
        }
        fn open_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            if self.archived(cx) {
                return;
            }
            let client = crate::HostClient::global(cx);
            let (projects, current) = client.thread(&self.thread, cx).map_or_else(
                || (Vec::new(), ProjectId::personal()),
                |thread| {
                    let projects: Vec<kg_domain::Project> = client.sidebar(cx).projects;
                    (projects, thread.project_id)
                },
            );
            if projects.is_empty() {
                return;
            }
            self.popover = None;
            let picker = project_picker::ProjectPicker::new(projects, current, window, cx, {
                move |this: &mut Self, event: &kg_kit::component::input::InputEvent, window, cx| {
                    use kg_kit::component::input::InputEvent as E;
                    match event {
                        E::Change => this.project_search(cx),
                        E::PressEnter { .. } => this.project_pick(window, cx),
                        E::Focus | E::Blur => {}
                    }
                }
            });
            picker.card.focus(window, cx);
            self.popover = Some(ActivePopover::Project(picker));
            cx.notify();
        }
        fn project_search(&mut self, cx: &mut Context<Self>) {
            if let Some(ActivePopover::Project(picker)) = &mut self.popover {
                picker.apply_query(cx);
            }
            cx.notify();
        }
        pub(super) fn project_step(&mut self, delta: isize, cx: &mut Context<Self>) {
            if let Some(ActivePopover::Project(picker)) = &mut self.popover {
                picker.step_wrap(delta);
            }
            cx.notify();
        }
        fn project_pick_at(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
            if let Some(ActivePopover::Project(picker)) = &mut self.popover {
                picker.card.search.cursor = index.min(picker.footer_index());
            }
            self.project_pick(window, cx);
        }
        fn project_pick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            let Some(ActivePopover::Project(picker)) = &self.popover else {
                return;
            };
            if picker.is_footer() {
                self.close_project(window, cx);
                cx.dispatch_action(&AddProject);
                return;
            }
            let Some(project) = picker.selected() else {
                return;
            };
            if project == picker.current {
                self.close_project(window, cx);
                return;
            }
            self.popover = None;
            cx.notify();
            cx.emit(ChatRequest::MoveTo(project));
            window.focus(&self.prompt.read(cx).focus_handle(cx), cx);
        }
        fn close_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            if !matches!(self.popover, Some(ActivePopover::Project(_))) {
                return;
            }
            self.popover = None;
            window.focus(&self.prompt.read(cx).focus_handle(cx), cx);
            cx.notify();
        }
        pub(super) fn close_project_to_chip(
            &mut self,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            if !matches!(self.popover, Some(ActivePopover::Project(_))) {
                return;
            }
            self.popover = None;
            match self.project_focus.clone() {
                Some(focus) => window.focus(&focus, cx),
                None => window.focus(&self.prompt.read(cx).focus_handle(cx), cx),
            }
            cx.notify();
        }
    }
}
#[cfg(feature = "desktop")]
pub(crate) mod prototype {
    use crate::design::Button;
    use crate::kagan::main_window;
    use crate::kagan::preview::state::Scripts;
    use crate::theme::{SpaceStep, TypeScale as _, fixed, radius, space};
    use crate::ui_observe::UiObserveExt as _;
    use crate::ui_registry::{Facts, Observed};
    use crate::web;
    use crate::web_page::{SyncAction, WebSurfaceState, WebViewPool, conceal_view, reveal_view};
    use gpui::prelude::FluentBuilder as _;
    use gpui::{
        AnyElement, App, ElementId, Entity, FocusHandle, InteractiveElement as _, IntoElement,
        ParentElement as _, Role, Styled as _, Window, div, px,
    };
    use kg_domain::ThreadId;
    use kg_kit::base::text::{MarkdownNode, MarkdownParseContext, markdown_ast};
    use kg_kit::component::ActiveTheme as _;
    use kg_kit::component::{h_flex, v_flex};
    pub(super) const NAME: &str = "prototype";
    const OVER_LIMIT: &str = "This prototype is over the 64 KB limit, so it stays as text.";
    const PAGE_CSS: &str = "html,body{background:transparent}body{overflow:auto}";
    fn policy(scripts: Scripts) -> String {
        let scripts = match scripts {
            Scripts::Inert => "'none'",
            Scripts::Run => "'unsafe-inline'",
        };
        format!(
            "default-src 'none'; script-src {scripts}; style-src 'unsafe-inline'; img-src data:; \
         font-src data:; base-uri 'none'; form-action 'none'; frame-src 'none'; object-src 'none'"
        )
    }
    pub(super) fn claim(
        node: &markdown_ast::Node,
        parse: &MarkdownParseContext<'_>,
        thread: &ThreadId,
        message: u64,
    ) -> Option<MarkdownNode> {
        claim_node(node, parse.source(), parse.offset(), thread, message)
    }
    fn claim_node(
        node: &markdown_ast::Node,
        source: &str,
        base: usize,
        thread: &ThreadId,
        message: u64,
    ) -> Option<MarkdownNode> {
        super::fence::claim(
            NAME,
            "Prototype",
            node,
            source,
            base,
            |lang| lang == NAME,
            |offset, bytes, body| Fence {
                thread: thread.clone(),
                message,
                offset,
                bytes,
                body,
            },
        )
    }
    pub(super) struct Fence {
        thread: ThreadId,
        message: u64,
        offset: usize,
        bytes: usize,
        body: Option<String>,
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub(crate) enum Key {
        Message {
            thread: ThreadId,
            message: u64,
            offset: usize,
        },
        Preview,
    }
    impl Fence {
        fn key(&self) -> Key {
            Key::Message {
                thread: self.thread.clone(),
                message: self.message,
                offset: self.offset,
            }
        }
    }
    struct ProtoMeta {
        body: String,
        theme: String,
        scripts: Scripts,
        source: bool,
        open: FocusHandle,
        reveal: FocusHandle,
        seen: u64,
    }
    type Held = crate::web_page::Held<Key, ProtoMeta>;
    #[derive(Default)]
    pub(crate) struct Prototypes {
        pool: WebViewPool<Key, ProtoMeta>,
        frame: u64,
        theme: String,
    }
    impl gpui::Global for Prototypes {}
    struct Placed {
        view: Option<Entity<kg_webview::WebView>>,
        note: Option<String>,
        source: bool,
        open: FocusHandle,
        reveal: FocusHandle,
    }
    impl Placed {
        fn of(held: &Held) -> Self {
            Self {
                view: held.state.view_cloned(),
                note: held.state.note().map(str::to_owned),
                source: held.meta.source,
                open: held.meta.open.clone(),
                reveal: held.meta.reveal.clone(),
            }
        }
    }
    pub(crate) fn sync(cx: &mut App) {
        if cx
            .try_global::<Prototypes>()
            .is_none_or(|p| p.pool.pages.is_empty())
        {
            return;
        }
        let theme = web::theme_css(cx);
        let (mut pool, drawn) = {
            let prototypes = cx.default_global::<Prototypes>();
            prototypes.theme = theme;
            prototypes.frame = prototypes.frame.wrapping_add(1);
            let drawn = prototypes.frame.wrapping_sub(1);
            (std::mem::take(&mut prototypes.pool), drawn)
        };
        pool.sync_visibility(
            |page| {
                let visible = page.meta.seen == drawn;
                page.meta.seen = drawn;
                SyncAction::Keep { visible }
            },
            cx,
        );
        cx.default_global::<Prototypes>().pool = pool;
    }
    pub(super) fn draw(node: &MarkdownNode, window: &mut Window, cx: &mut App) -> AnyElement {
        let Some(fence) = node.data::<Fence>() else {
            return div().into_any_element();
        };
        let Some(body) = fence.body.as_deref() else {
            return over_limit(fence, node.as_text(), cx);
        };
        let placed = place(&fence.key(), body, Scripts::Inert, window, cx);
        frame(fence, &placed, cx)
    }
    pub(crate) fn panel(
        text: &str,
        scripts: Scripts,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let placed = place(&Key::Preview, text, scripts, window, cx);
        let facts = Facts {
            role: Role::Document,
            value: Some(format!("{} bytes", text.len()).into()),
            ..Facts::button("Prototype")
        };
        div()
            .id(ElementId::Name("preview-prototype".into()))
            .ui_observe_as(facts)
            .relative()
            .size_full()
            .min_h_0()
            .when_some(placed.view, gpui::ParentElement::child)
            .when_some(placed.note, |area, note| {
                area.child(sentence(
                    ElementId::Name("preview-prototype-note".into()),
                    note,
                    cx,
                ))
            })
            .into_any_element()
    }
    fn document(theme: &str, page: &str, scripts: Scripts) -> String {
        let head = format!(
            concat!(
                "<meta http-equiv=\"Content-Security-Policy\" content=\"{csp}\">",
                "<meta charset=\"utf-8\">",
                "<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">",
                "<style>{theme}{css}</style>"
            ),
            csp = policy(scripts),
            theme = theme,
            css = PAGE_CSS,
        );
        let lower = page.to_ascii_lowercase();
        let Some(at) = head_insertion(&lower) else {
            return format!("<!DOCTYPE html><html><head>{head}</head><body>{page}</body></html>");
        };
        let (before, after) = page.split_at(at);
        format!("{before}{head}{after}")
    }
    fn is_own_load(target: &str, document: &str) -> bool {
        target == "about:blank" || target == data_url(document)
    }
    fn data_url(document: &str) -> String {
        format!(
            "data:text/html;charset=utf-8;base64,{}",
            kg_domain::base64::encode(document.as_bytes())
        )
    }
    fn head_insertion(lower: &str) -> Option<usize> {
        let trimmed = lower.trim_start_matches(|c: char| c.is_ascii_whitespace());
        let leading = lower.len() - trimmed.len();
        let after = trimmed.strip_prefix("<!doctype")?;
        let boundary = after.chars().next()?;
        if !(boundary == '>' || boundary == '/' || boundary.is_ascii_whitespace()) {
            return None;
        }
        let end = after.find('>')?;
        Some(leading + "<!doctype".len() + end + 1)
    }
    fn block(fence: &Fence, cx: &App) -> Observed<gpui::Stateful<gpui::Div>> {
        v_flex()
            .id(element_id(&fence.key(), ""))
            .ui_observe_as(Facts {
                role: Role::Document,
                value: Some(format!("{} bytes", fence.bytes).into()),
                ..Facts::button("Prototype")
            })
            .w_full()
            .gap(px(space(SpaceStep::Xs, cx)))
    }
    fn frame(fence: &Fence, placed: &Placed, cx: &mut App) -> AnyElement {
        let mut block = block(fence, cx).child(
            v_flex()
                .rounded(px(radius(cx)))
                .border_1()
                .border_color(cx.theme().border)
                .overflow_hidden()
                .child(toolbar(fence, placed, cx))
                .child(page_area(fence, placed, cx)),
        );
        if placed.source {
            let text = fence.body.as_deref().unwrap_or_default();
            block = block.child(super::fence::source_block(
                element_id(&fence.key(), "text"),
                "Prototype source",
                text,
                cx,
            ));
        }
        block.into_any_element()
    }
    fn toolbar(fence: &Fence, placed: &Placed, cx: &App) -> AnyElement {
        let tall = px(crate::theme::control_height(cx));
        let open = fence.body.clone().unwrap_or_default();
        h_flex()
            .flex_none()
            .justify_end()
            .items_center()
            .gap(px(space(SpaceStep::Xs, cx)))
            .h(tall)
            .px(px(space(SpaceStep::Xs, cx)))
            .bg(cx.theme().background)
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                Button::quiet(element_name(&fence.key(), "open"), "Open in Preview")
                    .focus(&placed.open)
                    .on_click(move |_, window, cx| open_in_preview(open.clone(), window, cx)),
            )
            .child(
                Button::quiet(
                    element_name(&fence.key(), "reveal"),
                    if placed.source {
                        "Hide source"
                    } else {
                        "Show source"
                    },
                )
                .focus(&placed.reveal)
                .on_click({
                    let key = fence.key();
                    move |_, _, cx| toggle_source(&key, cx)
                }),
            )
            .into_any_element()
    }
    fn page_area(fence: &Fence, placed: &Placed, cx: &App) -> AnyElement {
        div()
            .id(element_id(&fence.key(), "page"))
            .ui_container()
            .relative()
            .w_full()
            .h(px(fixed::PROTOTYPE_HEIGHT))
            .bg(cx.theme().background)
            .when_some(placed.view.clone(), gpui::ParentElement::child)
            .when_some(placed.note.clone(), |area, note| {
                area.child(sentence(element_id(&fence.key(), "note"), note, cx))
            })
            .into_any_element()
    }
    fn over_limit(fence: &Fence, text: &str, cx: &App) -> AnyElement {
        block(fence, cx)
            .child(
                div()
                    .id(element_id(&fence.key(), "note"))
                    .ui_container()
                    .type_caption(cx)
                    .text_color(cx.theme().muted_foreground)
                    .child(OVER_LIMIT),
            )
            .child(super::fence::source_block(
                element_id(&fence.key(), "text"),
                "Prototype source",
                text,
                cx,
            ))
            .into_any_element()
    }
    fn sentence(id: ElementId, text: String, cx: &App) -> AnyElement {
        div()
            .id(id)
            .ui_container()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .p(px(space(SpaceStep::Md, cx)))
            .type_caption(cx)
            .text_color(cx.theme().muted_foreground)
            .child(text)
            .into_any_element()
    }
    fn element_name(key: &Key, part: &str) -> String {
        let base = match key {
            Key::Message {
                thread,
                message,
                offset,
            } => format!("chat-prototype-{}-{message}-{offset}", thread.0),
            Key::Preview => "preview-prototype".to_owned(),
        };
        if part.is_empty() {
            base
        } else {
            format!("{base}-{part}")
        }
    }
    fn element_id(key: &Key, part: &str) -> ElementId {
        ElementId::Name(element_name(key, part).into())
    }
    fn open_in_preview(text: String, window: &mut Window, cx: &mut App) {
        let Some((_, kagan)) = main_window::front(cx) else {
            return;
        };
        kagan.update(cx, |kagan, cx| kagan.show_prototype(text, window, cx));
    }
    fn toggle_source(key: &Key, cx: &mut App) {
        let Some(page) = cx
            .default_global::<Prototypes>()
            .pool
            .pages
            .iter_mut()
            .find(|page| page.key == *key)
        else {
            return;
        };
        page.meta.source = !page.meta.source;
        cx.refresh_windows();
    }
    fn place(key: &Key, body: &str, scripts: Scripts, window: &mut Window, cx: &mut App) -> Placed {
        if cx.default_global::<Prototypes>().theme.is_empty() {
            let theme = web::theme_css(cx);
            cx.default_global::<Prototypes>().theme = theme;
        }
        let stamp = cx.default_global::<Prototypes>().frame;
        let found = cx.default_global::<Prototypes>().pool.find(key);
        let Some(index) = found else {
            let theme = cx.default_global::<Prototypes>().theme.clone();
            let (view, note) = build(&document(&theme, body, scripts), window, cx);
            let placed = Placed {
                view: view.clone(),
                note: note.clone(),
                source: false,
                open: cx.focus_handle(),
                reveal: cx.focus_handle(),
            };
            let state = WebSurfaceState::built(view, note);
            let mut pool = std::mem::take(&mut cx.default_global::<Prototypes>().pool);
            pool.save(
                None,
                Held {
                    key: key.clone(),
                    state,
                    meta: ProtoMeta {
                        body: body.to_owned(),
                        theme,
                        scripts,
                        source: false,
                        open: placed.open.clone(),
                        reveal: placed.reveal.clone(),
                        seen: stamp,
                    },
                },
            );
            pool.evict_oldest(
                fixed::PROTOTYPE_WARM,
                |page| page.meta.seen,
                |_| true,
                |_| true,
                cx,
            );
            cx.default_global::<Prototypes>().pool = pool;
            return placed;
        };
        let (rebuild, current) = {
            let prototypes = &mut *cx.default_global::<Prototypes>();
            let theme_changed = prototypes.pool.pages[index].meta.theme != prototypes.theme;
            let page = &mut prototypes.pool.pages[index];
            page.meta.seen = stamp;
            let rebuild = theme_changed || page.meta.body != body || page.meta.scripts != scripts;
            (rebuild, Placed::of(page))
        };
        if !rebuild {
            if let Some(view) = &current.view {
                reveal_view(view, cx);
            }
            return current;
        }
        if let Some(view) = &current.view {
            conceal_view(view, cx);
        }
        let theme = cx.default_global::<Prototypes>().theme.clone();
        let (view, note) = build(&document(&theme, body, scripts), window, cx);
        let placed = {
            let page = &mut cx.default_global::<Prototypes>().pool.pages[index];
            body.clone_into(&mut page.meta.body);
            page.meta.theme = theme;
            page.meta.scripts = scripts;
            page.state = WebSurfaceState::built(view, note);
            Placed::of(page)
        };
        if let Some(view) = &placed.view {
            reveal_view(view, cx);
        }
        placed
    }
    #[cfg(test)]
    impl Prototypes {
        pub(crate) fn frames(&self) -> Vec<Key> {
            self.pool
                .pages
                .iter()
                .map(|page| page.key.clone())
                .collect()
        }
        pub(crate) fn scripts(&self, key: &Key) -> Option<Scripts> {
            self.pool
                .pages
                .iter()
                .find(|page| page.key == *key)
                .map(|page| page.meta.scripts)
        }
    }
    fn built(
        result: Result<Entity<kg_webview::WebView>, String>,
    ) -> (Option<Entity<kg_webview::WebView>>, Option<String>) {
        match result {
            Ok(view) => (Some(view), None),
            Err(error) => (None, Some(crate::web_page::failure(&error))),
        }
    }
    #[cfg(test)]
    fn build(
        _: &str,
        _: &mut Window,
        _: &mut App,
    ) -> (Option<Entity<kg_webview::WebView>>, Option<String>) {
        (None, None)
    }
    #[cfg(not(test))]
    fn build(
        document: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> (Option<Entity<kg_webview::WebView>>, Option<String>) {
        let html = document.to_owned();
        let own = html.clone();
        built(crate::web_page::open_view(
            crate::web_page::WebSurfaceKind::Prototype,
            window,
            cx,
            move |builder| {
                builder
                    .with_html(html)
                    .with_navigation_handler(move |target| is_own_load(&target, &own))
                    .with_file_dialog(false)
                    .with_drag_drop(false)
            },
        ))
    }
    #[cfg(test)]
    mod tests;
}
mod queue {
    use crate::design::note::ComposerNote;
    use crate::design::{IconButton, SpaceStep, space};
    use crate::kagan::chat::view::{ChatView, Editing};
    use crate::kagan::controls::control;
    use crate::theme::{TypeScale as _, row_height};
    use crate::ui_observe::UiObserveExt as _;
    use crate::ui_registry::Facts;
    use gpui::{
        AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
        SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
    };
    use kg_domain::{Op, QueuedMessage, ThreadOp};
    use kg_kit::component::ActiveTheme as _;
    use kg_kit::component::tooltip::Tooltip;
    use kg_kit::component::{Icon, Sizable as _, h_flex, v_flex};
    use kg_kit::icons::IconName;
    const STEER: &str = "Steer now: cancel the reply and send this next";
    pub(super) fn rows(view: &ChatView, cx: &mut Context<ChatView>) -> Option<AnyElement> {
        let held: Vec<QueuedMessage> = crate::HostClient::global(cx).queued(&view.thread, cx);
        if held.is_empty() || view.archived(cx) {
            return None;
        }
        let editing = view.editing.as_ref().and_then(Editing::queued_id);
        let mut list = v_flex()
            .id("chat-queue")
            .w_full()
            .gap(px(space(SpaceStep::Xs, cx)))
            .child(
                div()
                    .id("chat-queue-label")
                    .ui_observe_as(Facts::label("Queued", "Queued"))
                    .type_caption(cx)
                    .text_color(cx.theme().muted_foreground)
                    .child("Queued"),
            );
        for row in &held {
            list = list.child(if editing == Some(row.id) {
                view.draw_queued_editor(cx)
            } else {
                line(row, cx)
            });
        }
        Some(list.into_any_element())
    }
    fn line(row: &QueuedMessage, cx: &mut Context<ChatView>) -> AnyElement {
        let summary = if row.text.trim().is_empty() {
            row.attachments
                .iter()
                .map(kg_domain::Attachment::name)
                .collect::<Vec<_>>()
                .join(", ")
        } else {
            super::kind::one_line(&row.text)
        };
        let text: SharedString = summary.into();
        let full: SharedString = if row.attachments.is_empty() {
            row.text.clone().into()
        } else {
            format!(
                "{text} · {} {}",
                row.attachments.len(),
                if row.attachments.len() == 1 {
                    "file"
                } else {
                    "files"
                }
            )
            .into()
        };
        let message = row.id;
        h_flex()
            .id(named(&format!("chat-queue-{message}")))
            .ui_observe_as(Facts::label("Queued message", text.clone()))
            .h(px(row_height(cx)))
            .overflow_hidden()
            .px(px(space(SpaceStep::Sm, cx)))
            .gap(px(space(SpaceStep::Sm, cx)))
            .items_center()
            .rounded(cx.theme().radius)
            .bg(cx.theme().secondary)
            .tooltip(move |window, cx| Tooltip::new(full.clone()).build(window, cx))
            .child(
                Icon::new(IconName::CornerDownRight)
                    .xsmall()
                    .text_color(cx.theme().muted_foreground),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .type_caption(cx)
                    .child(text),
            )
            .child(action(
                &format!("chat-queue-steer-{message}"),
                "Steer now",
                IconName::CornerDownRight,
                STEER,
                cx.listener(move |this, _, window, cx| this.steer_queued(message, window, cx)),
            ))
            .child(action(
                &format!("chat-queue-edit-{message}"),
                "Edit",
                IconName::Pencil,
                "Edit this message",
                cx.listener(move |this, _, window, cx| this.start_queued(message, window, cx)),
            ))
            .child(action(
                &format!("chat-queue-delete-{message}"),
                "Delete",
                IconName::Trash,
                "Delete this message, so it is never sent",
                cx.listener(move |this, _, window, cx| this.delete_queued(message, window, cx)),
            ))
            .into_any_element()
    }
    fn action(
        id: &str,
        label: &'static str,
        icon: IconName,
        tip: &'static str,
        click: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
    ) -> AnyElement {
        control(
            named(id),
            Facts::button(label),
            IconButton::new(format!("{id}-button"), icon, label)
                .tooltip(tip)
                .on_click(click),
        )
        .into_any_element()
    }
    fn named(id: &str) -> ElementId {
        ElementId::Name(id.to_owned().into())
    }
    impl ChatView {
        fn settled(&mut self, result: Result<kg_domain::OpResult, kg_domain::OpError>) {
            self.notice = result
                .err()
                .map(|error| ComposerNote::failed(format!("{error}")));
        }
        pub(super) fn steer_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            let Some((text, attachments)) = self.take_submission(window, cx) else {
                return;
            };
            self.flush_queued_mode(cx);
            self.run(
                Op::Thread(ThreadOp::Steer {
                    id: self.thread.clone(),
                    text: Some(text),
                    message: None,
                    attachments,
                }),
                window,
                cx,
                |this, result, window, cx| match result {
                    Ok(_) => this.clear_composer(window, cx),
                    Err(error) => this.notice = Some(ComposerNote::failed(format!("{error}"))),
                },
            );
        }
        fn steer_queued(&mut self, message: u64, window: &mut Window, cx: &mut Context<Self>) {
            self.run(
                Op::Thread(ThreadOp::Steer {
                    id: self.thread.clone(),
                    text: None,
                    message: Some(message),
                    attachments: Vec::new(),
                }),
                window,
                cx,
                |this, result, _, _| this.settled(result),
            );
        }
        fn delete_queued(&mut self, message: u64, window: &mut Window, cx: &mut Context<Self>) {
            self.run(
                Op::Thread(ThreadOp::Unqueue {
                    id: self.thread.clone(),
                    message,
                }),
                window,
                cx,
                |this, result, _, _| this.settled(result),
            );
        }
    }
}
mod refs {
    use crate::design::{IconButton, SpaceStep, control_height, space};
    use crate::kagan::chat::view::ChatView;
    use crate::kagan::controls::{control, reported};
    use crate::theme::TypeScale as _;
    use crate::ui_observe::UiObserveExt as _;
    use crate::ui_registry::Facts;
    use gpui::{
        AnyElement, App, Context, ElementId, Focusable as _, InteractiveElement as _, IntoElement,
        ParentElement as _, Styled as _, Window, div, px,
    };
    use kg_domain::ThreadId;
    use kg_kit::component::ActiveTheme as _;
    use kg_kit::component::{Icon, Sizable as _, h_flex};
    use kg_kit::icons::IconName;
    pub(super) fn parse_thread_ref(raw: &str) -> Option<ThreadId> {
        let text = raw.trim().trim_matches(['"', '\'']);
        let id = text
            .strip_prefix("@thread:")
            .or_else(|| text.strip_prefix("thread:"))
            .unwrap_or(text);
        let id = id.trim_end_matches([',', '.', ';', ':', ')', ']', '}', '"', '\'']);
        if !id.starts_with("thr_") {
            return None;
        }
        let candidate = ThreadId(id.to_owned());
        candidate.plain().then_some(candidate)
    }
    pub(super) fn title_of(id: &ThreadId, cx: &App) -> String {
        resolve(id, cx).map_or_else(|| id.0.clone(), |(title, _)| title)
    }
    pub(super) fn exists(id: &ThreadId, cx: &App) -> bool {
        resolve(id, cx).is_some()
    }
    pub(super) fn resolve(id: &ThreadId, cx: &App) -> Option<(String, bool)> {
        let thread = crate::HostClient::global(cx).thread(id, cx)?;
        Some((thread.title, thread.archived_at.is_some()))
    }
    pub(super) fn row(
        refs: &[ThreadId],
        window: &mut Window,
        cx: &mut Context<ChatView>,
    ) -> Option<AnyElement> {
        if refs.is_empty() {
            return None;
        }
        let mut list = div()
            .id("chat-thread-refs")
            .ui_container()
            .w_full()
            .flex()
            .flex_wrap()
            .gap(px(space(SpaceStep::Xs, cx)))
            .pb(px(space(SpaceStep::Xs, cx)));
        for (index, id) in refs.iter().enumerate() {
            list = list.child(pill(id, index, window, cx));
        }
        Some(list.into_any_element())
    }
    fn pill(
        id: &ThreadId,
        index: usize,
        window: &mut Window,
        cx: &mut Context<ChatView>,
    ) -> AnyElement {
        let title = title_of(id, cx);
        let remove_tip = format!("Remove thread reference {title}");
        let remove_focus =
            crate::design::tab_stop(window, cx, format!("chat-thread-ref-{index}-remove-focus"));
        let chrome = h_flex()
            .id(ElementId::Name(
                format!("chat-thread-ref-{index}-chip").into(),
            ))
            .h(px(control_height(cx)))
            .px(px(space(SpaceStep::Sm, cx)))
            .gap(px(space(SpaceStep::Xs, cx)))
            .items_center()
            .rounded(px(crate::theme::radius(cx)))
            .bg(cx.theme().background)
            .child(
                Icon::new(IconName::MessagesSquare)
                    .xsmall()
                    .text_color(cx.theme().muted_foreground),
            )
            .child(
                div()
                    .min_w_0()
                    .max_w(px(crate::design::geometry::chat::FILE_CHIP_MAX))
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .type_caption(cx)
                    .child(title.clone()),
            )
            .child(control(
                ElementId::Name(format!("chat-thread-ref-{index}-remove-button").into()),
                Facts {
                    focus: Some(remove_focus.clone()),
                    ..Facts::button(remove_tip.clone())
                },
                IconButton::new(
                    format!("chat-thread-ref-{index}-remove-icon"),
                    IconName::X,
                    remove_tip.clone(),
                )
                .tooltip(remove_tip)
                .focus(&remove_focus)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.remove_thread_ref(index, window, cx);
                })),
            ));
        reported(
            format!("chat-thread-ref-{index}"),
            Facts {
                ..Facts::label(format!("Thread {title}"), title)
            },
            chrome,
        )
        .into_any_element()
    }
    impl ChatView {
        pub(super) fn mention_attachments(&self, cx: &App) -> Vec<kg_domain::Attachment> {
            self.thread_refs
                .iter()
                .map(|id| kg_domain::Attachment::Mention {
                    of: kg_domain::MentionOf::Thread,
                    name: title_of(id, cx),
                    uri: format!("kg://thread/{}", id.0),
                })
                .collect()
        }
        pub(super) fn push_thread_ref(&mut self, id: kg_domain::ThreadId, cx: &mut Context<Self>) {
            if self.thread_refs.contains(&id) {
                return;
            }
            self.thread_refs.push(id);
            self.save_composer(cx);
            cx.notify();
        }
        pub(super) fn remove_thread_ref(
            &mut self,
            index: usize,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            if index < self.thread_refs.len() {
                self.thread_refs.remove(index);
                self.save_composer(cx);
                self.after_ref_removed(window, cx);
                cx.notify();
            }
        }
        pub(super) fn save_composer(&mut self, cx: &mut Context<Self>) {
            let text = self.prompt.read(cx).value().to_string();
            super::draft::keep_all(
                &self.thread,
                text,
                self.attachments(),
                self.thread_refs.clone(),
                self.handoff.clone(),
                cx,
            );
        }
        pub(super) fn pop_ref_at_caret(
            &mut self,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) -> bool {
            if self.thread_refs.is_empty() {
                return false;
            }
            let prompt = self.prompt.read(cx);
            if !prompt.focus_handle(cx).is_focused(window) {
                return false;
            }
            if prompt.selected_range() != (0..0) {
                return false;
            }
            self.thread_refs.pop();
            self.save_composer(cx);
            self.after_ref_removed(window, cx);
            cx.notify();
            true
        }
    }
}
mod render {
    use super::{CONTEXT, composer, work};
    use crate::design::geometry::chat::TRANSCRIPT_ROW_INSET;
    use crate::design::{IconButton, SpaceStep, fixed, space};
    use crate::kagan::actions::{CancelTurn, ContinueInNewThread, EditMessage, SendChat};
    use crate::kagan::attention;
    use crate::kagan::chat::view::{ChatView, Place};
    use crate::kagan::controls::reported;
    use crate::theme::TypeScale as _;
    use crate::ui_observe::UiObserveExt as _;
    use crate::ui_registry::Facts;
    use gpui::prelude::FluentBuilder as _;
    use gpui::{
        AnyElement, App, Bounds, Context, Focusable as _, InteractiveElement as _, IntoElement,
        MouseButton, ParentElement as _, Pixels, Render, SharedString, StyleRefinement,
        Styled as _, Window, div, px,
    };
    use kg_kit::component::ActiveTheme as _;
    use kg_kit::component::message_scroller::{MessageScroller, MessageScrollerState};
    use kg_kit::component::scroll::Scrollbar;
    use kg_kit::component::v_flex;
    impl Render for ChatView {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            self.render_with(None, window, cx)
        }
    }
    impl ChatView {
        pub(crate) fn render_with(
            &mut self,
            transcript: Option<AnyElement>,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) -> AnyElement {
            if self.frame.focus_prompt {
                cx.defer_in(window, |this, window, cx| {
                    this.frame.focus_prompt = false;
                    let focus = this.prompt.read(cx).focus_handle(cx);
                    window.focus(&focus, cx);
                });
            }
            let answering = self.answering(cx);
            let running = self.running(cx);
            let body = match transcript {
                Some(transcript) => transcript,
                None => self.transcript(window, cx).into_any_element(),
            };
            let below = composer::bottom(self, answering, running, window, cx);
            let title = (self.place == Place::Embedded).then(|| {
                crate::HostClient::global(cx)
                    .thread(&self.thread, cx)
                    .map_or_else(|| self.thread.0.clone(), |thread| thread.title)
            });
            let root = v_flex()
                .size_full()
                .min_h_0()
                .key_context(CONTEXT)
                .on_action(
                    cx.listener(|this, _: &CancelTurn, window, cx| this.cancel_turn(window, cx)),
                )
                .on_action(
                    cx.listener(|this, _: &SendChat, window, cx| this.steer_draft(window, cx)),
                )
                .on_action(
                    cx.listener(|this, _: &EditMessage, window, cx| this.edit_message(window, cx)),
                )
                .on_action(cx.listener(|this, _: &ContinueInNewThread, window, cx| {
                    this.continue_thread(window, cx);
                }))
                .when_some(title, |root, title| {
                    root.child(
                        div()
                            .id("chat-embedded-thread")
                            .ui_observe_as(Facts::label("Thread", title.clone()))
                            .flex_none()
                            .px(px(space(SpaceStep::Lg, cx)))
                            .pt(px(space(SpaceStep::Sm, cx)))
                            .type_caption(cx)
                            .text_color(cx.theme().muted_foreground)
                            .child(title),
                    )
                })
                .child(body)
                .child(below);
            crate::ui_observe::frame_scope(root, &self.frame_bounds).into_any_element()
        }
    }
    impl ChatView {
        pub(super) fn awaiting(&self, cx: &App) -> Option<SharedString> {
            let attention = attention::global(cx);
            let asked = attention
                .read(cx)
                .questions
                .iter()
                .find(|asked| asked.thread_id == self.thread && !asked.is_permission())?;
            Some(format!("Waiting for answer {}", asked.title).into())
        }
        fn transcript(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let weak = cx.weak_entity();
            let scroller = self.scroller.clone();
            let empty = self.transcript.rows.is_empty();
            let empty_text = composer::empty_text(self, cx);
            let top = scroller.read(cx).logical_scroll_top();
            let cut = top.item_ix > 0 || top.offset_in_item > px(0.);
            let away = scroller.read(cx).is_scrolled_up();
            let list =
                MessageScroller::new("chat-rows", scroller.clone(), move |index, window, cx| {
                    row_at(&weak, index, window, cx)
                })
                .with_row_style(
                    StyleRefinement::default()
                        .px(px(TRANSCRIPT_ROW_INSET))
                        .pb(px(0.)),
                )
                .with_list_style(
                    StyleRefinement::default()
                        .pt(px(space(SpaceStep::Sm, cx)))
                        .pb(px(space(SpaceStep::Sm, cx))),
                )
                .with_bottom_fade(cx.theme().background);
            v_flex()
                .id("chat-transcript")
                .ui_container()
                .relative()
                .flex_1()
                .min_h_0()
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| this.copied_release(window, cx)),
                )
                .on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| this.copied_release(window, cx)),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_h_0()
                        .gap(px(space(SpaceStep::Xs, cx)))
                        .when(empty, |column| {
                            column
                                .max_w(px(composer::COLUMN))
                                .mx_auto()
                                .w_full()
                                .px(px(space(SpaceStep::Lg, cx)))
                                .items_center()
                                .justify_center()
                                .child(nothing_yet(empty_text.clone().into(), cx))
                        })
                        .when(!empty, |column| {
                            let measured = cx.weak_entity();
                            column.child(
                                div()
                                    .flex_1()
                                    .min_h_0()
                                    .on_children_prepainted(
                                        move |bounds: Vec<Bounds<Pixels>>, _, cx| {
                                            let width = bounds.first().map(|b| {
                                                b.size.width.as_f32() - 2. * TRANSCRIPT_ROW_INSET
                                            });
                                            let height =
                                                bounds.first().map(|b| b.size.height.as_f32());
                                            _ = measured.update(cx, |this, cx| {
                                                if this.row_width != width
                                                    || this.track_height != height
                                                {
                                                    this.row_width = width;
                                                    this.track_height = height;
                                                    let view = cx.entity_id();
                                                    cx.defer(move |cx| cx.notify(view));
                                                }
                                            });
                                        },
                                    )
                                    .child(list),
                            )
                        }),
                )
                .when(cut, |root| root.child(top_fade(cx)))
                .when(away, |root| {
                    root.child(jump_to_latest(scroller.clone(), window, cx))
                })
        }
        pub(super) fn compact(tokens: u64) -> String {
            if tokens >= 1_000_000 {
                format!("{}M", tokens / 1_000_000)
            } else if tokens >= 1_000 {
                format!("{}K", tokens / 1_000)
            } else {
                tokens.to_string()
            }
        }
    }
    fn nothing_yet(text: SharedString, cx: &App) -> AnyElement {
        div()
            .id("chat-empty")
            .ui_observe_as(Facts::label(text.clone(), text.clone()))
            .type_body(cx)
            .text_color(cx.theme().muted_foreground)
            .child(text)
            .into_any_element()
    }
    fn top_fade(cx: &App) -> AnyElement {
        let ground = cx.theme().background;
        div()
            .id("chat-top-fade")
            .ui_container()
            .absolute()
            .left_0()
            .right(Scrollbar::width())
            .top_0()
            .h(px(space(SpaceStep::Xl, cx)))
            .bg(gpui::linear_gradient(
                180.,
                gpui::linear_color_stop(ground, 0.),
                gpui::linear_color_stop(ground.opacity(0.), 1.),
            ))
            .into_any_element()
    }
    fn jump_to_latest(
        scroller: gpui::Entity<MessageScrollerState>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let focus = crate::design::tab_stop(window, cx, "chat-jump-focus");
        div()
            .absolute()
            .left_0()
            .right_0()
            .bottom(px(space(SpaceStep::Sm, cx)))
            .flex()
            .justify_center()
            .child(reported(
                "chat-jump",
                Facts {
                    focus: Some(focus.clone()),
                    ..Facts::button("Jump to latest")
                },
                IconButton::secondary(
                    "chat-jump-button",
                    kg_kit::icons::IconName::ArrowDown,
                    "Jump to latest",
                )
                .focus(&focus)
                .on_click(move |_, _, cx| {
                    scroller.update(cx, MessageScrollerState::scroll_to_end);
                }),
            ))
            .into_any_element()
    }
    fn row_at(
        weak: &gpui::WeakEntity<ChatView>,
        index: usize,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let (row, rows, working, waiting) = weak
            .read_with(cx, |this, cx| {
                (
                    this.transcript.rows.get(index).cloned(),
                    this.transcript.rows.len(),
                    this.working,
                    this.awaiting(cx),
                )
            })
            .unwrap_or((None, 0, false, None));
        let tail = index + 1 == rows + usize::from(working) + usize::from(waiting.is_some());
        let gap = if tail { 0. } else { space(SpaceStep::Sm, cx) };
        let Some(row) = row else {
            let child = if index == rows && working {
                working_row(cx)
            } else {
                waiting.map_or_else(
                    || div().into_any_element(),
                    |waiting| {
                        div()
                            .id("chat-waiting")
                            .ui_observe_as(Facts::label(waiting.clone(), waiting.clone()))
                            .type_caption(cx)
                            .text_color(cx.theme().muted_foreground)
                            .child(waiting)
                            .into_any_element()
                    },
                )
            };
            return column().pb(px(gap)).child(child).into_any_element();
        };
        let open = weak
            .read_with(cx, |this, cx| this.is_open(index, cx))
            .unwrap_or(false);
        let live = weak
            .read_with(cx, |this, cx| {
                this.busy(cx) && index + 1 == this.transcript.rows.len()
            })
            .unwrap_or(false);
        column()
            .pb(px(gap))
            .child(work::row_element(&row, open, live, 0., weak, window, cx))
            .into_any_element()
    }
    fn column() -> gpui::Div {
        div().max_w(px(composer::COLUMN)).mx_auto().w_full()
    }
    fn working_row(cx: &mut App) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        div()
            .id("chat-working")
            .ui_observe_as(Facts::label("Working", "working"))
            .h(px(crate::theme::row_height(cx)))
            .flex()
            .items_center()
            .gap(px(fixed::GAP_ICON))
            .text_color(muted)
            .type_caption(cx)
            .child(crate::theme::Tone::Busy.mark(cx))
            .child("Working…")
            .into_any_element()
    }
}
mod state {
    use super::part;
    use super::{draft, embed};
    use crate::design::note::ComposerNote;
    use crate::kagan::attention;
    use crate::kagan::chat::part::model::{RowKey, Staged};
    use crate::kagan::chat::picker::state::Files;
    use crate::kagan::chat::view::{
        ActivePopover, BOX_ROWS, Cards, ChatRequest, ChatView, Editing, FrameState, Handoff, Pages,
        Place, TICK, Ticker,
    };
    use gpui::{
        App, AppContext as _, Context, FocusHandle, Focusable, ScrollHandle, SharedString,
        Subscription, Window,
    };
    use kg_domain::{ThreadId, program_label};
    use kg_kit::base::TextSelection;
    use kg_kit::component::input::TextareaState;
    use kg_kit::component::message_scroller::MessageScrollerState;
    use std::collections::{BTreeMap, BTreeSet};
    fn box_keys(window: &Window, cx: &mut Context<ChatView>) -> Subscription {
        let this = cx.weak_entity();
        let here = window.window_handle();
        cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() != here {
                return;
            }
            if !this.read_with(cx, |this, _| this.visible).unwrap_or(false) {
                return;
            }
            let key = event.keystroke.key.as_str();
            if key == "backspace" && !event.keystroke.modifiers.modified() {
                let popped = this
                    .update(cx, |this, cx| this.pop_ref_at_caret(window, cx))
                    .unwrap_or(false);
                if popped {
                    cx.stop_propagation();
                }
                return;
            }
            if !matches!(key, "up" | "down" | "enter" | "tab" | "escape") {
                return;
            }
            let taken = this
                .update(cx, |this, cx| {
                    if matches!(key, "up" | "down")
                        && this.history_key(&event.keystroke, window, cx)
                    {
                        return true;
                    }
                    if matches!(this.popover, Some(ActivePopover::Project(_))) {
                        match event.keystroke.key.as_str() {
                            "tab" => {
                                let delta = if event.keystroke.modifiers.shift {
                                    -1
                                } else {
                                    1
                                };
                                this.project_step(delta, cx);
                                return true;
                            }
                            "escape" => {
                                this.close_project_to_chip(window, cx);
                                return true;
                            }
                            _ => {}
                        }
                    }
                    this.picker_key(&event.keystroke, window, cx)
                })
                .unwrap_or(false);
            if taken {
                cx.stop_propagation();
            }
        })
    }
    struct Restored {
        attachments: Vec<Staged>,
        thread_refs: Vec<ThreadId>,
        handoff: Option<Handoff>,
    }
    fn restore_draft(
        thread: &ThreadId,
        prompt: &gpui::Entity<TextareaState>,
        window: &mut Window,
        cx: &mut App,
    ) -> Restored {
        let Some(found) = draft::of(thread, cx) else {
            return Restored {
                attachments: Vec::new(),
                thread_refs: Vec::new(),
                handoff: None,
            };
        };
        let end = found.text.len();
        let restored = Restored {
            attachments: found.attachments.iter().cloned().map(Staged::new).collect(),
            thread_refs: found.thread_refs.clone(),
            handoff: found.handoff.clone(),
        };
        prompt.update(cx, |prompt, cx| {
            prompt.set_value(found.text, window, cx);
            prompt.set_selected_range(end..end, cx);
        });
        restored
    }
    fn watch_workspace(window: &mut Window, cx: &mut Context<ChatView>) -> Subscription {
        crate::HostClient::global(cx).subscribe_workspace_in(
            window,
            cx,
            |this, event, window, cx| {
                let sync = match event {
                    kg_core::WorkspaceEvent::Event { event, .. }
                        if event.thread_id == this.thread =>
                    {
                        this.absorb(event, cx);
                        false
                    }
                    kg_core::WorkspaceEvent::Changed => {
                        if !this.visible {
                            return;
                        }
                        this.sync_folder(cx);
                        this.read_children(cx);
                        true
                    }
                    kg_core::WorkspaceEvent::Queue(id)
                    | kg_core::WorkspaceEvent::Waiting(id)
                    | kg_core::WorkspaceEvent::Finished(id) => *id == this.thread,
                    _ => false,
                };
                if sync {
                    this.sync_in(window, cx);
                }
            },
        )
    }
    impl ChatView {
        pub(crate) fn new(
            thread: ThreadId,
            place: Place,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) -> Self {
            let prompt = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, BOX_ROWS));
            let restored = restore_draft(&thread, &prompt, window, cx);
            let prompt_watch = cx.subscribe_in(&prompt, window, |this, _, event, window, cx| {
                this.prompt_event(event, window, cx);
            });
            let scroller = cx.new(|cx| MessageScrollerState::new(0, cx));
            let scroller_watch = cx.observe(&scroller, |this, _, cx| {
                this.older_at_top(cx);
                if this.frame.scroller_quiet {
                    this.frame.scroller_quiet = false;
                } else {
                    cx.notify();
                }
            });
            let keys = box_keys(window, cx);
            let chat = cx.weak_entity();
            let cards = cx.new(|_| Cards::new(chat));
            let attention = attention::global(cx);
            let questions = cx.observe_in(&attention, window, |this, _, window, cx| {
                this.question_left(window, cx);
                this.sync_in(window, cx);
            });
            let events = watch_workspace(window, cx);
            let folder_key = crate::kagan::ThreadKey::of(thread.clone(), cx);
            let mut this = Self {
                thread,
                place,
                transcript: part::Transcript::default(),
                pages: Pages::Waiting,
                pending: Vec::new(),
                oldest_seq: None,
                oldest_boundary: None,
                turn_starts: Vec::new(),
                boundary_events: Vec::new(),
                boundary_rows: 0,
                boundary_after: None,
                stream: Vec::new(),
                stream_task: None,
                frame: FrameState::default(),
                frame_bounds: crate::ui_observe::FrameBounds::default(),
                older_task: None,
                prompt,
                history: crate::kagan::chat::composer::history::PromptHistory::default(),
                attachments: restored.attachments,
                thread_refs: restored.thread_refs,
                handoff: restored.handoff,
                acp_catalog: None,
                catalog_task: None,
                scroller,
                more: BTreeSet::new(),
                popover: None,
                composer_scroll: ScrollHandle::new(),
                dismissed: None,
                files: Files::Idle,
                file_folders: Vec::new(),
                folder_key,
                command_hint: None,
                editing: None,
                message_focus: BTreeMap::new(),
                working: false,
                visible: true,
                row_width: None,
                track_height: None,
                ticker: Ticker::default(),
                column: None,
                notice: None,
                sending: None,
                pending_mode_switch: None,
                queued_mode_switch: None,
                controls_focus: cx.focus_handle(),
                project_focus: None,
                cards,
                asking: false,
                load_task: None,
                _events: events,
                _prompt: prompt_watch,
                _scroller: scroller_watch,
                _questions: questions,
                _keys: keys,
            };
            if place == Place::Embedded {
                let chat = cx.weak_entity();
                embed::register(&this.thread, chat, cx);
            }
            this.sync_placeholder(window, cx);
            this.load(cx);
            this
        }
        pub(crate) fn thread(&self) -> &ThreadId {
            &self.thread
        }
        #[cfg(test)]
        pub(crate) fn scroller_state(&self, cx: &App) -> (usize, usize, bool) {
            let state = self.scroller.read(cx);
            (
                state.item_count(),
                state.logical_scroll_top().item_ix,
                state.is_scrolled_up(),
            )
        }
        #[cfg(test)]
        pub(crate) fn following_tail(&self, cx: &App) -> bool {
            self.scroller.read(cx).is_following_tail()
        }
        pub(crate) fn draft(&self, cx: &App) -> String {
            self.prompt.read(cx).value().to_string()
        }
        pub(crate) fn set_draft(
            &mut self,
            text: String,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            self.history.reset();
            self.prompt
                .update(cx, |prompt, cx| prompt.replace_all(text, window, cx));
            self.sync_placeholder(window, cx);
            cx.notify();
        }
        pub(in crate::kagan) fn paste_review(
            &mut self,
            text: &str,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            let mut next = self.prompt.read(cx).value().trim_end().to_owned();
            if !next.is_empty() {
                next.push_str("\n\n");
            }
            next.push_str(text);
            draft::text(&self.thread, next.clone(), cx);
            let end = next.len();
            self.set_draft(next, window, cx);
            self.prompt
                .update(cx, |prompt, cx| prompt.set_selected_range(end..end, cx));
            let focus = self.prompt.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
        }
        #[cfg(test)]
        pub(crate) fn is_visible(&self) -> bool {
            self.visible
        }
        pub(in crate::kagan) fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
            if self.visible == visible {
                return;
            }
            self.visible = visible;
            if visible {
                self.sync_folder(cx);
                self.read_children(cx);
                self.sync(cx);
            } else {
                self.tick(cx);
            }
        }
        pub(crate) fn reshown(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            self.visible = true;
            self.history.reset();
            self.sync_folder(cx);
            let restored = restore_draft(&self.thread, &self.prompt, window, cx);
            self.thread_refs = restored.thread_refs;
            self.attachments = restored.attachments;
            self.handoff = restored.handoff;
            if self.pages == Pages::Unread {
                self.load(cx);
            }
            self.read_children(cx);
            self.sync_in(window, cx);
            self.frame.scroller_quiet = true;
            self.scroller
                .update(cx, MessageScrollerState::scroll_to_end);
            cx.defer_in(window, |this, _, _| {
                this.frame.scroller_quiet = false;
            });
        }
        pub(super) fn sync_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            self.sync(cx);
            self.sync_placeholder(window, cx);
            self.sync_overlays(window, cx);
        }
        pub(super) fn sync(&mut self, cx: &mut Context<Self>) {
            self.sync_editing(cx);
            self.sync_asking(cx);
            self.sync_message_focus(cx);
            if !self.turn_open(cx) {
                self.flush_queued_mode(cx);
            }
            let plan = self
                .transcript
                .plan()
                .map(|(id, entries)| (id, entries.to_vec()));
            self.cards.update(cx, |cards, cx| cards.set_plan(plan, cx));
            self.working =
                self.answering(cx) && self.asked(cx).is_none() && !self.transcript.live_last();
            let desired = self.transcript.rows.len()
                + usize::from(self.working)
                + usize::from(self.awaiting(cx).is_some());
            let current = self.scroller.read(cx).item_count();
            if desired > current {
                self.frame.scroller_quiet = true;
                if !self
                    .scroller
                    .update(cx, |state, cx| state.append(desired - current, cx))
                {
                    self.frame.scroller_quiet = false;
                }
            } else if desired < current {
                self.frame.scroller_quiet = true;
                if !self
                    .scroller
                    .update(cx, |state, cx| state.splice(desired..current, 0, cx))
                {
                    self.frame.scroller_quiet = false;
                }
            }
            self.tick(cx);
            if self.visible {
                cx.notify();
            }
        }
        fn sync_message_focus(&mut self, cx: &mut Context<Self>) {
            let keys: BTreeSet<u64> = self.transcript.messages().map(|(key, _)| key).collect();
            self.message_focus.retain(|id, _| keys.contains(id));
            for key in keys {
                self.message_focus
                    .entry(key)
                    .or_insert_with(|| cx.focus_handle().tab_stop(true));
            }
        }
        fn sync_editing(&mut self, cx: &App) {
            let Some(id) = self.editing.as_ref().and_then(Editing::queued_id) else {
                return;
            };
            let held = crate::HostClient::global(cx).queued(&self.thread, cx);
            if self.archived(cx) || !held.iter().any(|row| row.id == id) {
                self.editing = None;
            }
        }
        fn sync_asking(&mut self, cx: &App) {
            if self.asked(cx).is_some() || self.waiting_question(cx) {
                self.asking = true;
                if self.picker().is_some() {
                    self.popover = None;
                }
            }
        }
        pub(super) fn tick(&mut self, cx: &mut Context<Self>) {
            self.ticker.live = self.visible && self.transcript.ticking(self.busy(cx));
            if !self.ticker.live || self.ticker.running {
                return;
            }
            self.ticker.running = true;
            self.ticker.task = Some(cx.spawn(async |this, cx| {
                loop {
                    cx.background_executor().timer(TICK).await;
                    let more = this
                        .update(cx, |this, cx| {
                            if !this.ticker.live {
                                this.ticker.running = false;
                                return false;
                            }
                            cx.notify();
                            true
                        })
                        .unwrap_or(false);
                    if !more {
                        break;
                    }
                }
            }));
        }
        pub(super) fn row_changed(&mut self, index: usize, cx: &mut Context<Self>) -> bool {
            self.scroller
                .update(cx, |state, cx| state.remeasure_items(index..index + 1, cx))
        }
        pub(super) fn read_children(&mut self, cx: &mut Context<Self>) {
            let snapshot = crate::HostClient::global(cx).snapshot(cx);
            let children = snapshot
                .threads
                .iter()
                .filter(|record| {
                    record.parent_thread_id.as_ref() == Some(&self.thread)
                        && record.status.running()
                })
                .map(|record| (record.id.clone(), SharedString::from(record.title.clone())))
                .collect::<Vec<_>>();
            self.cards
                .update(cx, |cards, cx| cards.set_children(children, cx));
        }
        pub(super) fn toggle(&mut self, key: RowKey, cx: &mut Context<Self>) {
            let answering = self.answering(cx);
            if let Some(index) = self.transcript.toggle(key, answering) {
                self.row_changed(index, cx);
            }
            cx.notify();
        }
        pub(super) fn is_open(&self, index: usize, cx: &App) -> bool {
            self.transcript.is_open(index, self.answering(cx))
        }
        pub(super) fn toggle_more(&mut self, row: u64, cx: &mut Context<Self>) {
            if !self.more.remove(&row) {
                self.more.insert(row);
            }
            if let Some(index) = self.transcript.rows.iter().position(|line| line.id == row) {
                self.row_changed(index, cx);
            }
            cx.notify();
        }
        pub(super) fn say(&mut self, text: String, cx: &mut Context<Self>) {
            self.notice = Some(ComposerNote::failed(text));
            cx.notify();
        }
        pub(super) fn copied_release(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            if !TextSelection::has_selection(window, cx) {
                return;
            }
            let text = TextSelection::selected_text(window, cx);
            if self.place == Place::Center {
                cx.defer_in(window, |this, window, cx| {
                    let focus = this.prompt.read(cx).focus_handle(cx);
                    focus.focus(window, cx);
                });
            }
            cx.emit(ChatRequest::Copied(text));
        }
        pub(in crate::kagan) fn say_copied(&mut self, cx: &mut Context<Self>) {
            self.prompt.update(cx, |prompt, cx| {
                let end = prompt.selected_range().end;
                prompt.set_selected_range(end..end, cx);
            });
            cx.notify();
        }
        pub(super) fn answering(&self, cx: &App) -> bool {
            self.running(cx) && self.busy(cx)
        }
        pub(super) fn busy(&self, cx: &App) -> bool {
            self.thread_state(cx).is_some_and(|(_, busy)| busy)
        }
        pub(super) fn running(&self, cx: &App) -> bool {
            self.thread_state(cx)
                .is_some_and(|(status, _)| status.running())
                || crate::HostClient::global(cx).resting(&self.thread, cx)
        }
        pub(super) fn archived(&self, cx: &App) -> bool {
            crate::HostClient::global(cx)
                .thread(&self.thread, cx)
                .is_some_and(|thread| thread.archived_at.is_some())
        }
        pub(super) fn thread_state(&self, cx: &App) -> Option<(kg_domain::ThreadStatus, bool)> {
            crate::HostClient::global(cx).thread_state(&self.thread, cx)
        }
        pub(super) fn who(&self, cx: &App) -> SharedString {
            crate::HostClient::global(cx)
                .thread(&self.thread, cx)
                .map_or_else(
                    || "Agent".into(),
                    |thread| program_label(&thread.provider).into(),
                )
        }
    }
    impl Focusable for ChatView {
        fn focus_handle(&self, cx: &App) -> FocusHandle {
            self.prompt.read(cx).focus_handle(cx)
        }
    }
}
mod thread_option {
    use crate::kagan::chat::view::ChatView;
    use crate::{
        design::{SpaceStep, radius, space},
        theme::TypeScale as _,
        ui_observe::UiObserveExt as _,
        ui_registry::Facts,
    };
    use gpui::{App, WeakEntity};
    use gpui::{
        ElementId, FontWeight, InteractiveElement as _, ParentElement as _, Styled as _, div,
        prelude::FluentBuilder as _, px,
    };
    use kg_domain::{ThreadOption, ThreadOptionValue, is_approve_all_mode};
    use kg_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex};
    use kg_kit::icons::IconName;
    pub(super) const MODEL: &str = "model";
    pub(super) const EFFORT: &str = "thought_level";
    pub(super) fn current(option: &ThreadOption) -> ThreadOptionValue {
        option
            .current()
            .cloned()
            .unwrap_or_else(|| ThreadOptionValue {
                value: option.value.clone(),
                name: option.value.clone(),
                description: None,
            })
    }
    pub(super) fn icon(option: &ThreadOption) -> IconName {
        if option.is_mode() {
            IconName::Bot
        } else if option.is(MODEL) {
            IconName::Cpu
        } else if option.is(EFFORT) {
            IconName::Gauge
        } else {
            IconName::SlidersHorizontal
        }
    }
    pub(super) fn describe(option: &ThreadOption, current: &ThreadOptionValue) -> String {
        match (&current.description, &option.description) {
            (Some(description), _) | (None, Some(description)) => {
                format!("{}: {}. {description}", option.name, current.name)
            }
            (None, None) => format!("{}: {}", option.name, current.name),
        }
    }
    const OFF_WORDS: [&str; 3] = ["off", "false", "disabled"];
    const ON_WORDS: [&str; 3] = ["on", "true", "enabled"];
    pub(super) struct Ends<'a> {
        pub(super) off: &'a ThreadOptionValue,
        pub(super) on: &'a ThreadOptionValue,
    }
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum End {
        Off,
        On,
    }
    pub(super) fn switch(option: &ThreadOption) -> Option<Ends<'_>> {
        let [first, second] = option.values.as_slice() else {
            return None;
        };
        match (end(first), end(second)) {
            (Some(End::Off), Some(End::On)) => Some(Ends {
                off: first,
                on: second,
            }),
            (Some(End::On), Some(End::Off)) => Some(Ends {
                off: second,
                on: first,
            }),
            _ => None,
        }
    }
    fn end(value: &ThreadOptionValue) -> Option<End> {
        let words = [value.value.to_lowercase(), value.name.to_lowercase()];
        if words.iter().any(|word| OFF_WORDS.contains(&word.as_str())) {
            Some(End::Off)
        } else if words.iter().any(|word| ON_WORDS.contains(&word.as_str())) {
            Some(End::On)
        } else {
            None
        }
    }
    pub(super) fn send(
        weak: &WeakEntity<ChatView>,
        option: &str,
        value: &str,
        action: &crate::kagan::PersonAction,
        cx: &mut App,
    ) {
        weak.update(cx, |this, cx| {
            this.choose(option.to_owned(), value.to_owned(), Some(action), cx);
        })
        .ok();
    }
    pub(super) fn value_line(
        value: &ThreadOptionValue,
        risky: bool,
        mark: &str,
        cx: &App,
    ) -> gpui::Div {
        let muted = cx.theme().muted_foreground;
        let color = if risky {
            cx.theme().warning
        } else {
            cx.theme().foreground
        };
        let mut line = h_flex()
            .min_w_0()
            .w_full()
            .items_center()
            .gap(px(space(SpaceStep::Xs, cx)))
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(color)
                    .child(value.name.clone()),
            );
        if risky {
            line = line.child(
                div()
                    .id(ElementId::Name(mark.to_owned().into()))
                    .flex_none()
                    .ui_observe_as(Facts::label("Risk", "asks nothing"))
                    .child(
                        Icon::new(IconName::TriangleAlert)
                            .xsmall()
                            .text_color(color),
                    ),
            );
        }
        if is_approve_all_mode(&value.value) {
            line = line.child(
                div()
                    .id(ElementId::Name(format!("{mark}-pill").into()))
                    .flex_none()
                    .ui_observe_as(Facts::label("Risk", "No prompts"))
                    .px(px(space(SpaceStep::Xs, cx)))
                    .rounded(px(radius(cx)))
                    .border_1()
                    .border_color(cx.theme().warning)
                    .type_caption(cx)
                    .text_color(cx.theme().warning)
                    .child("No prompts"),
            );
        }
        div().flex().flex_col().min_w_0().child(line).when_some(
            value.description.clone(),
            |row, description| {
                row.child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .type_caption(cx)
                        .text_color(muted)
                        .child(description),
                )
            },
        )
    }
}
pub(crate) mod view {
    use crate::design::note::ComposerNote;
    use crate::kagan::chat::option_menu::state::Menu;
    use crate::kagan::chat::part;
    use crate::kagan::chat::part::Transcript;
    use crate::kagan::chat::part::model::Staged;
    use crate::kagan::chat::picker::state::Files;
    use crate::kagan::project_picker::ProjectPicker;
    #[cfg(feature = "desktop")]
    use gpui::ClickEvent;
    use gpui::actions;
    use gpui::{Entity, EventEmitter};
    use gpui::{FocusHandle, ScrollHandle, Subscription};
    use gpui::{SharedString, WeakEntity};
    use kg_domain::PlanEntry;
    use kg_domain::ThreadOptionValue;
    use kg_domain::{Event, ProjectId, ProviderCatalog, ThreadId};
    use kg_kit::component::{input::TextareaState, message_scroller::MessageScrollerState};
    use std::collections::{BTreeMap, BTreeSet};
    use std::time::Duration;
    #[derive(Clone, PartialEq, Eq)]
    pub(in crate::kagan) enum ComposerMenu {
        Attach,
        Mode(String),
    }
    pub(super) enum ActivePopover {
        Option(Menu),
        Composer(ComposerMenu),
        Picker(crate::kagan::chat::picker::state::Picker),
        Project(ProjectPicker),
    }
    #[derive(Default)]
    pub(super) struct Ticker {
        pub(super) live: bool,
        pub(super) running: bool,
        pub(super) task: Option<gpui::Task<()>>,
    }
    #[derive(Default)]
    pub(super) struct FrameState {
        pub(super) scroller_quiet: bool,
        pub(super) focus_prompt: bool,
    }
    pub(crate) struct ChatView {
        pub(super) thread: ThreadId,
        pub(super) place: Place,
        pub(super) transcript: Transcript,
        pub(super) pages: Pages,
        pub(super) pending: Vec<Event>,
        pub(super) oldest_seq: Option<u64>,
        pub(super) oldest_boundary: Option<part::Boundary>,
        pub(super) turn_starts: Vec<u64>,
        pub(super) boundary_events: Vec<Event>,
        pub(super) boundary_rows: usize,
        pub(super) boundary_after: Option<part::Boundary>,
        pub(super) stream: Vec<Event>,
        pub(super) stream_task: Option<gpui::Task<()>>,
        pub(super) frame: FrameState,
        pub(super) frame_bounds: crate::ui_observe::FrameBounds,
        pub(super) older_task: Option<gpui::Task<()>>,
        pub(super) prompt: gpui::Entity<TextareaState>,
        pub(super) history: crate::kagan::chat::composer::history::PromptHistory,
        pub(super) attachments: Vec<Staged>,
        pub(in crate::kagan) thread_refs: Vec<ThreadId>,
        pub(in crate::kagan) handoff: Option<Handoff>,
        pub(in crate::kagan) acp_catalog: Option<Vec<ProviderCatalog>>,
        pub(super) catalog_task: Option<gpui::Task<()>>,
        pub(super) scroller: gpui::Entity<MessageScrollerState>,
        pub(super) more: BTreeSet<u64>,
        pub(super) popover: Option<ActivePopover>,
        pub(super) composer_scroll: ScrollHandle,
        pub(super) dismissed: Option<String>,
        pub(super) files: Files,
        pub(super) file_folders: Vec<String>,
        pub(super) folder_key: Option<crate::kagan::ThreadKey>,
        pub(super) command_hint: Option<(String, String)>,
        pub(super) editing: Option<Editing>,
        pub(super) message_focus: BTreeMap<u64, gpui::FocusHandle>,
        pub(super) working: bool,
        pub(super) visible: bool,
        pub(super) row_width: Option<f32>,
        pub(super) track_height: Option<f32>,
        pub(super) ticker: Ticker,
        pub(super) column: Option<f32>,
        pub(super) notice: Option<ComposerNote>,
        pub(super) sending: Option<gpui::Task<()>>,
        pub(super) pending_mode_switch: Option<super::mode_switch::PendingModeSwitch>,
        pub(super) queued_mode_switch: Option<super::mode_switch::QueuedModeSwitch>,
        pub(super) controls_focus: FocusHandle,
        pub(super) project_focus: Option<FocusHandle>,
        pub(super) cards: gpui::Entity<Cards>,
        pub(super) asking: bool,
        pub(super) load_task: Option<gpui::Task<()>>,
        pub(super) _events: Subscription,
        pub(super) _prompt: Subscription,
        pub(super) _scroller: Subscription,
        pub(super) _questions: Subscription,
        pub(super) _keys: Subscription,
    }
    pub(crate) enum ChatRequest {
        Select(ThreadId),
        Review(String),
        #[cfg(feature = "desktop")]
        Link {
            url: SharedString,
            event: ClickEvent,
        },
        NewThreadHere,
        MoveTo(ProjectId),
        FocusWork,
        Copied(String),
        Note(String),
    }
    impl EventEmitter<ChatRequest> for ChatView {}
    pub(super) struct Cards {
        pub(super) open: BTreeSet<&'static str>,
        pub(super) children: Vec<(ThreadId, SharedString)>,
        pub(super) plan: Option<(u64, Vec<PlanEntry>)>,
        pub(super) chat: WeakEntity<ChatView>,
    }
    pub(super) enum EditTarget {
        Queued(u64),
        Sent { seq: u64, staged: Vec<Staged> },
    }
    pub(super) struct Editing {
        pub(super) target: EditTarget,
        pub(super) text: Entity<TextareaState>,
        pub(super) _watch: Subscription,
    }
    #[derive(Clone, Copy, PartialEq, Eq)]
    pub(crate) enum Place {
        Center,
        Embedded,
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub(crate) struct Handoff {
        pub(super) provider: String,
        pub(super) provider_label: String,
        pub(super) model: Option<ThreadOptionValue>,
        pub(super) source_thread: ThreadId,
        pub(super) auto_seeded_prefix: bool,
    }
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub(super) enum Pages {
        #[default]
        Waiting,
        Unread,
        Held {
            above: Above,
        },
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(super) enum Above {
        More,
        End,
        Failed,
    }
    actions!(chat, [PickComposerRow]);
    pub(super) const BOX_ROWS: usize = 6;
    pub(super) const TICK: Duration = Duration::from_secs(1);
}
mod work {
    use crate::design::geometry::chat::LIVE_PREVIEW_INDENT;
    use crate::design::{SpaceStep, space};
    use crate::kagan::chat::body;
    use crate::kagan::chat::ids::named;
    use crate::kagan::chat::kind::{self, pick, plural, span_text};
    use crate::kagan::chat::part::model::{
        GroupState, Row, RowKind, ThoughtRow, ToolRow, ToolStage, TurnRow,
    };
    use crate::kagan::chat::view::ChatView;
    use crate::theme::{Tone, TypeScale as _};
    use crate::ui_observe::UiObserveExt as _;
    use crate::ui_registry::Facts;
    use gpui::{
        AnyElement, App, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
        SharedString, Styled as _, WeakEntity, Window, div, px,
    };
    use kg_domain::{Role, Timestamp, TurnOutcome, WorkKind};
    use kg_kit::component::ActiveTheme as _;
    use kg_kit::component::{Icon, Sizable as _};
    use kg_kit::icons::IconName;
    use std::path::Path;
    use std::rc::Rc;
    mod cut_cache {
        use gpui::SharedString;
        use std::cell::RefCell;
        use std::collections::{HashMap, VecDeque};
        pub(super) struct CutKey {
            pub(super) title: String,
            pub(super) label: Option<String>,
            pub(super) badge: Option<String>,
            pub(super) state: Option<&'static str>,
            pub(super) meta: Option<String>,
            pub(super) dims: (bool, [u32; 6]),
            pub(super) family: SharedString,
            pub(super) ui_family: SharedString,
        }
        pub(super) struct CutProbe<'a> {
            pub(super) title: &'a str,
            pub(super) label: Option<&'a str>,
            pub(super) badge: Option<&'a str>,
            pub(super) state: Option<&'static str>,
            pub(super) meta: Option<&'a str>,
            pub(super) dims: (bool, [u32; 6]),
            pub(super) family: &'a str,
            pub(super) ui_family: &'a str,
        }
        impl CutProbe<'_> {
            pub(super) fn hash(&self) -> u64 {
                use std::hash::{Hash as _, Hasher as _};
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                self.title.hash(&mut hasher);
                self.label.hash(&mut hasher);
                self.badge.hash(&mut hasher);
                self.state.hash(&mut hasher);
                self.meta.hash(&mut hasher);
                self.dims.hash(&mut hasher);
                self.family.hash(&mut hasher);
                self.ui_family.hash(&mut hasher);
                hasher.finish()
            }
        }
        impl CutKey {
            fn matches(&self, probe: &CutProbe<'_>) -> bool {
                self.title == probe.title
                    && self.label.as_deref() == probe.label
                    && self.badge.as_deref() == probe.badge
                    && self.state == probe.state
                    && self.meta.as_deref() == probe.meta
                    && self.dims == probe.dims
                    && self.family.as_ref() == probe.family
                    && self.ui_family.as_ref() == probe.ui_family
            }
        }
        const CUT_CACHE_CAP: usize = 256;
        struct CutCache {
            entries: HashMap<u64, (CutKey, String)>,
            order: VecDeque<u64>,
        }
        impl CutCache {
            fn new() -> Self {
                Self {
                    entries: HashMap::new(),
                    order: VecDeque::new(),
                }
            }
            fn get(&mut self, hash: u64, probe: &CutProbe<'_>) -> Option<String> {
                let hit = self
                    .entries
                    .get(&hash)
                    .filter(|(key, _)| key.matches(probe))
                    .map(|(_, shown)| shown.clone())?;
                self.touch(hash);
                Some(hit)
            }
            fn touch(&mut self, hash: u64) {
                if let Some(at) = self.order.iter().position(|key| *key == hash) {
                    self.order.remove(at);
                }
                self.order.push_back(hash);
            }
            fn insert(&mut self, hash: u64, key: CutKey, shown: String) {
                if self.entries.len() >= CUT_CACHE_CAP && !self.entries.contains_key(&hash) {
                    while let Some(oldest) = self.order.pop_front() {
                        if self.entries.remove(&oldest).is_some() {
                            break;
                        }
                    }
                }
                self.entries.insert(hash, (key, shown));
                self.touch(hash);
            }
        }
        thread_local! {
            static CUT_CACHE: RefCell<CutCache> = RefCell::new(CutCache::new());
        }
        pub(super) fn get(hash: u64, probe: &CutProbe<'_>) -> Option<String> {
            CUT_CACHE.with(|cache| cache.borrow_mut().get(hash, probe))
        }
        pub(super) fn insert(hash: u64, key: CutKey, shown: String) {
            CUT_CACHE.with(|cache| cache.borrow_mut().insert(hash, key, shown));
        }
    }
    mod row {
        use super::cut_cache::{self, CutKey, CutProbe};
        use super::pick;
        use crate::design::geometry::chat as geo;
        use crate::design::{SpaceScale as _, SpaceStep, fixed, space, text_width};
        use crate::kagan::chat::kind::cut;
        use crate::kagan::chat::part::model::RowKey;
        use crate::kagan::chat::view::ChatView;
        use crate::theme::{Tone, TypeScale as _, row_height};
        use crate::ui_observe::UiObserveExt as _;
        use crate::ui_registry::Facts;
        use gpui::WeakEntity;
        use gpui::prelude::FluentBuilder as _;
        use gpui::{
            AnyElement, App, ElementId, FocusHandle, FontWeight, InteractiveElement as _,
            IntoElement, KeyDownEvent, ParentElement as _, SharedString,
            StatefulInteractiveElement as _, Styled as _, Window, div, px,
        };
        use kg_kit::component::ActiveTheme as _;
        use kg_kit::component::tooltip::Tooltip;
        use kg_kit::component::{Icon, Sizable as _, h_flex};
        use kg_kit::icons::IconName;
        use std::rc::Rc;
        pub(super) fn body_indent(rail: bool) -> f32 {
            if rail {
                geo::RAIL_MARGIN + 1. + geo::RAIL_PAD
            } else {
                geo::NESTED_PAD
            }
        }
        pub(super) struct Face {
            pub(super) id: gpui::ElementId,
            pub(super) key: RowKey,
            pub(super) icon: IconName,
            pub(super) kind: String,
            pub(super) label: Option<String>,
            pub(super) title: Option<String>,
            pub(super) tip: Option<String>,
            pub(super) name: Option<String>,
            pub(super) title_mono: bool,
            pub(super) badge: Option<String>,
            pub(super) meta: Option<String>,
            pub(super) icons: Vec<AnyElement>,
            pub(super) word: &'static str,
            pub(super) fold: Fold,
            pub(super) tone: Tone,
            pub(super) state: Option<&'static str>,
            pub(super) weight: FontWeight,
            pub(super) rail: bool,
            pub(super) settle: bool,
            pub(super) indent: f32,
            pub(super) body: Option<AnyElement>,
        }
        pub(super) fn state_of(tone: Tone) -> Option<&'static str> {
            matches!(tone, Tone::Busy | Tone::Failed).then(|| tone.word())
        }
        fn cut_to(
            title: &str,
            face: &Face,
            width: Option<f32>,
            window: &mut Window,
            cx: &App,
        ) -> String {
            let Some(width) = width else {
                return title.to_owned();
            };
            let mono = face.title_mono;
            let ui_family = cx.theme().font_family.clone();
            let family = if mono {
                cx.theme().mono_font_family.clone()
            } else {
                ui_family.clone()
            };
            let size = crate::theme::type_caption(cx);
            let dims = (
                mono,
                [
                    face.weight.0.to_bits(),
                    width.to_bits(),
                    face.indent.to_bits(),
                    size.to_bits(),
                    space(SpaceStep::Sm, cx).to_bits(),
                    space(SpaceStep::Xs, cx).to_bits(),
                ],
            );
            let probe = CutProbe {
                title,
                label: face.label.as_deref(),
                badge: face.badge.as_deref(),
                state: face.state,
                meta: face.meta.as_deref(),
                dims,
                family: &family,
                ui_family: &ui_family,
            };
            let hash = probe.hash();
            if let Some(hit) = cut_cache::get(hash, &probe) {
                return hit;
            }
            let room = room(face, width, window, cx);
            let full = text_width(title, &family, size, FontWeight::NORMAL, window);
            let shown = if full <= room {
                title.to_owned()
            } else {
                let mut fits = |keep: usize| {
                    text_width(&cut(title, keep), &family, size, FontWeight::NORMAL, window) <= room
                };
                let (mut lo, mut hi) = (0, title.chars().count());
                while lo < hi {
                    let mid = (lo + hi).div_ceil(2);
                    if fits(mid) {
                        lo = mid;
                    } else {
                        hi = mid - 1;
                    }
                }
                cut(title, lo)
            };
            let key = CutKey {
                title: title.to_owned(),
                label: face.label.clone(),
                badge: face.badge.clone(),
                state: face.state,
                meta: face.meta.clone(),
                dims,
                family,
                ui_family,
            };
            cut_cache::insert(hash, key, shown.clone());
            shown
        }
        fn room(face: &Face, width: f32, window: &mut Window, cx: &App) -> f32 {
            let ui = cx.theme().font_family.clone();
            let small = crate::theme::type_caption(cx);
            let caption = crate::theme::type_caption(cx);
            let row_gap = space(SpaceStep::Sm, cx);
            let row_inset = space(SpaceStep::Sm, cx);
            let badge_pad = space(SpaceStep::Xs, cx) * 2. + 2.;
            let mut spare = width - face.indent - row_inset - geo::ROW_LEAD - row_gap;
            if let Some(label) = face.label.as_deref() {
                spare -= text_width(label, &ui, small, face.weight, window) + row_gap;
            }
            if let Some(badge) = face.badge.as_deref() {
                spare -= row_gap
                    + badge_pad
                    + text_width(badge, &ui, caption, FontWeight::NORMAL, window);
            }
            if face.state.is_some() || face.meta.is_some() {
                spare -= row_gap + geo::SLOT_PAD;
                if let Some(word) = face.state {
                    spare -= text_width(word, &ui, caption, FontWeight::NORMAL, window);
                }
                if face.state.is_some() && face.meta.is_some() {
                    spare -= geo::SLOT_GAP;
                }
                if let Some(meta) = face.meta.as_deref() {
                    spare -= text_width(meta, &ui, caption, FontWeight::NORMAL, window);
                }
            }
            spare
        }
        #[derive(Clone, Copy)]
        pub(super) enum Fold {
            None,
            Closed,
            Open,
        }
        impl Fold {
            pub(super) fn of(expandable: bool, open: bool) -> Self {
                match (expandable, open) {
                    (false, _) => Self::None,
                    (true, true) => Self::Open,
                    (true, false) => Self::Closed,
                }
            }
            pub(super) fn open(self) -> bool {
                matches!(self, Self::Open)
            }
            pub(super) fn expandable(self) -> bool {
                !matches!(self, Self::None)
            }
        }
        pub(super) fn face(
            mut face: Face,
            weak: &WeakEntity<ChatView>,
            window: &mut Window,
            cx: &mut App,
        ) -> AnyElement {
            let focus = crate::design::tab_stop(window, cx, face.id.clone());
            let toggle: Rc<dyn Fn(&mut App)> = {
                let weak = weak.clone();
                let key = face.key;
                Rc::new(move |cx| {
                    _ = weak.update(cx, |this, cx| this.toggle(key, cx));
                })
            };
            let body = face.body.take();
            let rail = face.rail;
            let tone = face.tone;
            let key = face.key;
            let settle = face.settle;
            let on_rail = (face.indent - body_indent(true)).abs() < f32::EPSILON;
            let line = line(face, &focus, toggle, weak, window, cx);
            let mut row = div().relative().child(line);
            if on_rail {
                row = row.child(crate::design::motion::meridian_node(
                    node(key, "node"),
                    tone,
                    cx,
                ));
            }
            let row = row.when_some(body, |row, body| {
                let mut frame = div()
                    .relative()
                    .pt(px(space(SpaceStep::Xs, cx)))
                    .when(rail, |frame| {
                        frame.ml(px(geo::RAIL_MARGIN)).pl(px(geo::RAIL_PAD + 1.))
                    })
                    .when(!rail, |frame| frame.pl(px(geo::NESTED_PAD)));
                if rail {
                    frame = frame.child(if tone == Tone::Busy {
                        crate::design::motion::rail_bar(node(key, "rail"), Tone::Busy.color(cx), cx)
                    } else {
                        div()
                            .absolute()
                            .left_0()
                            .top_0()
                            .bottom_0()
                            .w(px(fixed::HAIRLINE))
                            .bg(cx.theme().border)
                            .into_any_element()
                    });
                }
                row.child(frame.child(body))
            });
            if settle {
                crate::design::motion::settle_row(node(key, "settle"), row, cx)
            } else {
                row.into_any_element()
            }
        }
        fn line(
            mut face: Face,
            focus: &gpui::FocusHandle,
            toggle: Rc<dyn Fn(&mut App)>,
            weak: &WeakEntity<ChatView>,
            window: &mut Window,
            cx: &mut App,
        ) -> impl IntoElement {
            let width = weak.read_with(cx, |this, _| this.row_width).ok().flatten();
            let shown = face
                .title
                .as_deref()
                .map(|title| cut_to(title, &face, width, window, cx));
            let name = shown.as_ref().map_or_else(
                || face.kind.clone(),
                |title| format!("{} {title}", face.kind),
            );
            let name = match face.state {
                Some(word) => format!("{name} {word}"),
                None => name,
            };
            let value = format!(
                "{} · {}",
                pick(face.fold.open(), "expanded", "collapsed"),
                face.tone.word()
            );
            let tooltip = face
                .tip
                .take()
                .or_else(|| face.title.take())
                .or(face.name.take());
            face.title = shown;
            let id = face.id.clone();
            let expandable = face.fold.expandable();
            let toggle: Rc<dyn Fn(&mut App)> = if expandable { toggle } else { Rc::new(|_| {}) };
            let hint = SharedString::from(face.word);
            let row = disclosure(id, focus, toggle, cx);
            content(row, face, cx)
                .group("chat-row")
                .ui_observe_as(Facts {
                    role: gpui::Role::Button,
                    name: name.into(),
                    value: Some(value.into()),
                    disabled: false,
                    selected: None,
                    focus: Some(focus.clone()),
                    hint: Some(hint),
                })
                .tab_stop(expandable)
                .h(px(row_height(cx)))
                .flex()
                .items_center()
                .gap_sm(cx)
                .pr(px(space(SpaceStep::Sm, cx)))
                .rounded(cx.theme().radius)
                .overflow_hidden()
                .when_some(tooltip, |line, tip| {
                    line.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                })
        }
        fn lead(face: &Face, cx: &App) -> gpui::Stateful<gpui::Div> {
            let muted = cx.theme().muted_foreground;
            let glyph = match (face.tone, face.fold.open()) {
                (_, true) => chevron(true, cx),
                (Tone::Busy, false) => {
                    crate::design::seal::lunar_seal(geo::SEAL_MARK, Tone::Busy.color(cx), cx)
                }
                (Tone::Waiting | Tone::Failed, false) => face.tone.mark(cx),
                _ => Icon::new(face.icon)
                    .xsmall()
                    .text_color(muted)
                    .into_any_element(),
            };
            let slot = div()
                .id(node(face.key, "lead"))
                .w(px(fixed::MARK_SLOT))
                .h_full()
                .flex_none()
                .relative()
                .flex()
                .items_center()
                .justify_center()
                .child(glyph);
            let slot = if face.label.is_some() {
                slot
            } else {
                let kind = face.kind.clone();
                slot.tooltip(move |window, cx| Tooltip::new(kind.clone()).build(window, cx))
            };
            if !face.fold.expandable() || face.fold.open() {
                return slot;
            }
            slot.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .invisible()
                    .group_hover("chat-row", gpui::Styled::visible)
                    .bg(cx.theme().list_hover)
                    .child(chevron(false, cx)),
            )
        }
        fn node(key: RowKey, part: &str) -> ElementId {
            match key {
                RowKey::Row(id) => ElementId::Name(format!("chat-row-{part}-{id}").into()),
                RowKey::Bundle(id) => {
                    ElementId::Name(format!("chat-row-bundle-{part}-{id}").into())
                }
                RowKey::Turn(id) => ElementId::Name(format!("chat-row-turn-{part}-{id}").into()),
            }
        }
        pub(crate) fn chevron(open: bool, cx: &App) -> AnyElement {
            Icon::new(if open {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            })
            .xsmall()
            .text_color(cx.theme().muted_foreground)
            .into_any_element()
        }
        pub(crate) fn disclosure(
            id: ElementId,
            focus: &FocusHandle,
            toggle: Rc<dyn Fn(&mut App)>,
            cx: &App,
        ) -> gpui::Stateful<gpui::Div> {
            let on_key = toggle.clone();
            div()
                .id(id)
                .track_focus(focus)
                .hover(|row| row.bg(cx.theme().list_hover))
                .focus_visible(|row| row.border_1().border_color(cx.theme().ring))
                .on_click(move |_, _, cx| toggle(cx))
                .on_key_down(move |event: &KeyDownEvent, _, cx| {
                    if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                        on_key(cx);
                    }
                })
        }
        fn content(
            row: gpui::Stateful<gpui::Div>,
            face: Face,
            cx: &mut App,
        ) -> gpui::Stateful<gpui::Div> {
            let muted = cx.theme().muted_foreground;
            let label_color = match (face.tone, face.fold.open()) {
                (Tone::Failed, _) => Tone::Failed.color(cx),
                (Tone::Busy, _) => Tone::Busy.color(cx),
                (_, true) => cx.theme().foreground,
                _ => muted,
            };
            let mut line = row.child(lead(&face, cx));
            if let Some(label) = face.label.clone() {
                let text = if face.tone == Tone::Busy {
                    crate::design::motion::busy_label(
                        node(face.key, "label-sheen"),
                        label,
                        label_color,
                        cx.theme().foreground,
                        cx,
                    )
                } else {
                    label.into_any_element()
                };
                line = line.child(
                    div()
                        .flex_none()
                        .type_caption(cx)
                        .font_weight(face.weight)
                        .whitespace_nowrap()
                        .text_color(label_color)
                        .child(text),
                );
            }
            if let Some(text) = face.title {
                let text = if face.tone == Tone::Busy {
                    crate::design::motion::busy_label(
                        node(face.key, "title-sheen"),
                        text,
                        muted,
                        cx.theme().foreground,
                        cx,
                    )
                } else {
                    text.into_any_element()
                };
                let title = div()
                    .id(node(face.key, "title"))
                    .ui_container()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .text_color(muted)
                    .child(text);
                let title = if face.title_mono {
                    title
                        .font_family(cx.theme().mono_font_family.clone())
                        .type_caption(cx)
                } else {
                    title.type_caption(cx)
                };
                line = line.child(title);
            }
            if let Some(badge) = face.badge {
                line = line.child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .h(px(fixed::MARK_SLOT))
                        .px(px(space(SpaceStep::Xs, cx)))
                        .flex()
                        .items_center()
                        .rounded(px(geo::BADGE_RADIUS))
                        .border_1()
                        .border_color(cx.theme().border)
                        .type_caption(cx)
                        .text_color(muted)
                        .child(badge),
                );
            }
            if !face.icons.is_empty() {
                line = line.child(
                    div()
                        .flex()
                        .flex_none()
                        .gap(px(fixed::GAP_TIGHT))
                        .children(face.icons),
                );
            }
            if face.state.is_some() || face.meta.is_some() {
                line = line.child(status_slot(
                    face.key, face.state, face.tone, face.meta, muted, cx,
                ));
            }
            line
        }
        fn status_slot(
            key: RowKey,
            state: Option<&'static str>,
            tone: Tone,
            meta: Option<String>,
            muted: gpui::Hsla,
            cx: &mut App,
        ) -> impl IntoElement {
            let word_id = node(key, "word");
            let meta_id = node(key, "meta");
            h_flex()
                .ml_auto()
                .pl(px(geo::SLOT_PAD))
                .flex_none()
                .items_center()
                .gap(px(geo::SLOT_GAP))
                .when_some(state, |slot, word| {
                    slot.child(
                        div()
                            .id(word_id)
                            .ui_container()
                            .flex_none()
                            .whitespace_nowrap()
                            .type_caption(cx)
                            .text_color(tone.color(cx))
                            .child(word),
                    )
                })
                .children(meta.map(|meta| {
                    div()
                        .id(meta_id)
                        .ui_observe_as(Facts::label(meta.clone(), meta.clone()))
                        .flex_none()
                        .whitespace_nowrap()
                        .type_caption(cx)
                        .text_color(muted)
                        .child(meta)
                }))
        }
    }
    use row::{Face, Fold, body_indent, face, state_of};
    pub(super) use row::{chevron, disclosure};
    #[derive(Clone, Copy)]
    pub(super) struct Frame {
        open: bool,
        live: bool,
        rail: bool,
        indent: f32,
        now: Option<Timestamp>,
    }
    pub(super) fn row_element(
        row: &Row,
        open: bool,
        live: bool,
        indent: f32,
        weak: &WeakEntity<ChatView>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let now = weak
            .read_with(cx, ChatView::busy)
            .unwrap_or(false)
            .then(|| crate::HostClient::global(cx).clock_now(cx));
        let at = cx.background_executor().now();
        let settle = matches!(&row.kind, RowKind::Work(_) | RowKind::Thought(_))
            && weak
                .read_with(cx, |this, _| this.transcript.settling(row.id, at))
                .unwrap_or(false);
        let frame = Frame {
            open,
            live,
            rail: indent == 0.,
            indent,
            now,
        };
        match &row.kind {
            RowKind::Message {
                role,
                text,
                staged,
                ending,
                refs,
                clock,
                ..
            } => {
                if weak
                    .read_with(cx, |this, _| this.editing_sent_seq())
                    .ok()
                    .flatten()
                    == Some(row.id)
                {
                    return ChatView::draw_sent_editor(weak, row.id, window, cx);
                }
                let focus = weak
                    .read_with(cx, |this, _| this.message_focus.get(&row.id).cloned())
                    .ok()
                    .flatten()
                    .unwrap_or_else(|| {
                        crate::design::tab_stop(window, cx, named("message", row.id))
                    });
                let Ok((who, thread)) = weak.read_with(cx, |this, cx| {
                    (ChatView::who(this, cx), this.thread.clone())
                }) else {
                    return div().into_any_element();
                };
                let menu = weak
                    .read_with(cx, |this, cx| {
                        super::message::Menu::of(this, weak, row.id, *role, text.clone(), cx)
                    })
                    .unwrap_or_else(|_| {
                        super::message::Menu::none(weak.clone(), row.id, text.clone())
                    });
                super::message_view(
                    super::message::Said {
                        id: row.id,
                        role: *role,
                        text,
                        refs,
                        staged,
                        clock,
                        who: if *role == Role::User { "You" } else { &who },
                        thread: &thread,
                        ending: *ending,
                        chat: weak,
                    },
                    menu,
                    focus,
                    weak.read_with(cx, |this, _| this.row_width).ok().flatten(),
                    window,
                    cx,
                )
            }
            RowKind::Thought(thought) => thought_row(row, thought, frame, settle, weak, window, cx),
            RowKind::Work(tool) => work_row(row, tool, frame, settle, weak, window, cx),
            RowKind::Bundle(members) => bundle_row(row, members, frame, weak, window, cx),
            RowKind::Notice(text) => super::notice_view(row.id, text, cx),
            RowKind::Turn(turn) => turn_row(row, turn, frame, weak, window, cx),
        }
    }
    pub(super) fn work_row(
        row: &Row,
        tool: &ToolRow,
        frame: Frame,
        settle: bool,
        weak: &WeakEntity<ChatView>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let kind = kind::of(&tool.call);
        let stage = tool.stage();
        let active = frame.live && stage == ToolStage::Running;
        let stage = if stage == ToolStage::Running && !frame.live {
            ToolStage::Settled
        } else {
            stage
        };
        let folder = weak.read_with(cx, ChatView::folder).ok().flatten();
        let body = frame
            .open
            .then(|| body::work_body(row.id, tool, &kind, folder.as_deref(), weak, window, cx))
            .map(IntoElement::into_any_element);
        let title = kind::title(&kind, &tool.call, folder.as_deref());
        let full = kind::title(&kind, &tool.call, None);
        let tip = full.filter(|full| Some(full) != title.as_ref());
        let tone = match (tool.failed(), stage) {
            (true, _) => Tone::Failed,
            (false, ToolStage::Waiting) => Tone::Waiting,
            (false, ToolStage::Running) => Tone::Busy,
            (false, ToolStage::Settled) => Tone::Done,
        };
        let label = kind::label(&kind, &tool.call, stage);
        let drawn = title
            .as_deref()
            .is_none_or(|title| !kind::leads_with_verb(title, &kind))
            .then(|| label.clone());
        let face = face(
            Face {
                id: named("work", row.id),
                key: row.key(),
                icon: kind::icon(&kind),
                kind: label,
                label: drawn,
                title,
                tip,
                name: kind::name(&kind, &tool.call),
                title_mono: kind::mono_title(&kind),
                badge: kind::badge(&kind),
                meta: kind::meta(&kind, tool, frame.now.filter(|_| active)),
                icons: Vec::new(),
                word: kind.word(),
                fold: Fold::of(kind::has_body(&kind, tool), frame.open),
                tone,
                state: state_of(tone),
                weight: FontWeight::NORMAL,
                rail: frame.rail,
                settle,
                indent: frame.indent,
                body,
            },
            weak,
            window,
            cx,
        );
        match active.then(|| live_preview(row.id, tool, cx)).flatten() {
            Some(preview) => div().child(face).child(preview).into_any_element(),
            None => face,
        }
    }
    fn live_preview(row: u64, tool: &ToolRow, cx: &mut App) -> Option<AnyElement> {
        if !tool.running() || kind::of(&tool.call) != WorkKind::Execute {
            return None;
        }
        let lines: Vec<&str> = kind::unfenced(tool.call.output.as_deref()?)
            .lines()
            .rev()
            .take(3)
            .collect();
        if lines.is_empty() {
            return None;
        }
        let mut lines = lines;
        lines.reverse();
        let text = lines.join("\n");
        Some(
            div()
                .id(gpui::ElementId::Name(format!("chat-preview-{row}").into()))
                .ui_observe_as(Facts {
                    role: gpui::Role::Label,
                    value: Some(text.into()),
                    ..Facts::button("Preview")
                })
                .pl(px(LIVE_PREVIEW_INDENT))
                .font_family(cx.theme().mono_font_family.clone())
                .type_caption(cx)
                .text_color(cx.theme().muted_foreground)
                .children(lines.into_iter().map(|line| {
                    div()
                        .whitespace_nowrap()
                        .child(SharedString::from(line.to_owned()))
                }))
                .into_any_element(),
        )
    }
    pub(super) fn thought_row(
        row: &Row,
        thought: &ThoughtRow,
        frame: Frame,
        settle: bool,
        weak: &WeakEntity<ChatView>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let label = if frame.live {
            "Thinking…".to_owned()
        } else {
            format!(
                "Thought for {}",
                span_text(kind::span_of(thought.from, thought.to))
            )
        };
        let body = frame
            .open
            .then(|| body::thought_body(row.id, &thought.text, weak, cx).into_any_element());
        let tone = if frame.live { Tone::Busy } else { Tone::Done };
        face(
            Face {
                id: named("thought", row.id),
                key: row.key(),
                icon: IconName::Brain,
                kind: label.clone(),
                label: Some(label),
                title: None,
                tip: None,
                name: None,
                title_mono: false,
                badge: None,
                meta: None,
                icons: Vec::new(),
                word: "thought",
                fold: Fold::of(!thought.text.is_empty(), frame.open),
                tone,
                state: state_of(tone),
                weight: FontWeight::NORMAL,
                rail: frame.rail,
                settle,
                indent: frame.indent,
                body,
            },
            weak,
            window,
            cx,
        )
    }
    pub(super) fn bundle_row(
        row: &Row,
        members: &[Rc<Row>],
        frame: Frame,
        weak: &WeakEntity<ChatView>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let span = members
            .iter()
            .filter_map(|member| match &member.kind {
                RowKind::Work(tool) => Some((tool.from, tool.to)),
                _ => None,
            })
            .fold(None::<(Timestamp, Timestamp)>, |seen, (from, to)| {
                Some(match seen {
                    Some((start, end)) => (start.min(from), end.max(to)),
                    None => (from, to),
                })
            })
            .map(|(from, to)| span_text(kind::span_of(from, to)));
        let icons: Vec<AnyElement> = members
            .iter()
            .filter_map(|member| match &member.kind {
                RowKind::Work(tool) => Some(
                    Icon::new(kind::icon(&kind::of(&tool.call)))
                        .xsmall()
                        .text_color(cx.theme().muted_foreground)
                        .into_any_element(),
                ),
                _ => None,
            })
            .collect();
        let explored = explored(members);
        let inner = frame.open.then(|| {
            members_under(
                members,
                false,
                frame.live,
                frame.indent + body_indent(frame.rail),
                weak,
                window,
                cx,
            )
        });
        face(
            Face {
                id: named("bundle", row.id),
                key: row.key(),
                icon: IconName::Layers,
                kind: explored.clone(),
                label: Some(explored),
                title: None,
                tip: None,
                name: None,
                title_mono: false,
                badge: None,
                meta: span,
                icons,
                word: "bundle",
                fold: Fold::of(!members.is_empty(), frame.open),
                tone: Tone::Done,
                state: None,
                weight: FontWeight::NORMAL,
                rail: frame.rail,
                settle: false,
                indent: frame.indent,
                body: inner,
            },
            weak,
            window,
            cx,
        )
    }
    fn explored(members: &[Rc<Row>]) -> String {
        let (files, searches, pages) = members.iter().fold((0, 0, 0), |counts, member| {
            let RowKind::Work(tool) = &member.kind else {
                return counts;
            };
            match kind::of(&tool.call) {
                WorkKind::Read => (counts.0 + 1, counts.1, counts.2),
                WorkKind::Search => (counts.0, counts.1 + 1, counts.2),
                WorkKind::Fetch => (counts.0, counts.1, counts.2 + 1),
                _ => counts,
            }
        });
        let mut words = Vec::new();
        if files > 0 {
            words.push(format!(
                "Explored {files} {}",
                plural(files, "file", "files")
            ));
        }
        if searches > 0 {
            words.push(format!(
                "searched {searches} {}",
                plural(searches, "time", "times")
            ));
        }
        if pages > 0 {
            words.push(format!(
                "fetched {pages} {}",
                plural(pages, "page", "pages")
            ));
        }
        words.join(", ")
    }
    fn current(members: &[Rc<Row>], folder: Option<&Path>) -> Option<String> {
        match &members.last()?.kind {
            RowKind::Work(tool) => Some(match kind::step(&tool.call, folder) {
                (label, Some(title)) => format!("{label} {title}"),
                (label, None) => label,
            }),
            RowKind::Thought(_) => Some("Thinking…".to_owned()),
            RowKind::Bundle(inner) => Some(explored(inner)),
            _ => None,
        }
    }
    pub(super) fn turn_row(
        row: &Row,
        turn: &TurnRow,
        frame: Frame,
        weak: &WeakEntity<ChatView>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let TurnRow {
            from,
            to,
            state,
            members,
        } = turn;
        let folder = weak.read_with(cx, ChatView::folder).ok().flatten();
        let busy = matches!(state, GroupState::Open)
            && weak.read_with(cx, ChatView::busy).unwrap_or_default();
        let state = match state {
            GroupState::Open if !busy => GroupState::Ended(TurnOutcome::Interrupted),
            state => *state,
        };
        let live = state == GroupState::Open;
        let to = frame.now.filter(|_| live).map_or(*to, |now| (*to).max(now));
        let span = span_text(kind::span_of(*from, to));
        let steps = members.len();
        let label = match state {
            GroupState::Open => format!("Working · {steps} {}", plural(steps, "step", "steps")),
            GroupState::RunEnded | GroupState::Ended(TurnOutcome::Completed) => format!(
                "Worked for {span} · {steps} {}",
                plural(steps, "step", "steps")
            ),
            GroupState::Ended(TurnOutcome::Failed) => format!("Worked for {span} ·"),
            GroupState::Ended(TurnOutcome::Interrupted) => format!("Worked for {span} · stopped"),
        };
        let tone = match state {
            GroupState::Open => Tone::Busy,
            GroupState::Ended(TurnOutcome::Failed) => Tone::Failed,
            GroupState::RunEnded | GroupState::Ended(_) => Tone::Done,
        };
        let failed = state == GroupState::Ended(TurnOutcome::Failed);
        let body = frame.open.then(|| {
            members_under(
                members,
                failed,
                live,
                frame.indent + body_indent(frame.rail),
                weak,
                window,
                cx,
            )
        });
        face(
            Face {
                id: named("turn", row.id),
                key: row.key(),
                icon: IconName::Footprints,
                kind: label.clone(),
                label: Some(label),
                title: live.then(|| current(members, folder.as_deref())).flatten(),
                tip: None,
                name: None,
                title_mono: false,
                badge: None,
                meta: live.then_some(span),
                icons: Vec::new(),
                word: "turn",
                fold: Fold::of(!members.is_empty(), frame.open),
                tone,
                state: if live { None } else { state_of(tone) },
                weight: FontWeight::MEDIUM,
                rail: true,
                settle: false,
                indent: frame.indent,
                body,
            },
            weak,
            window,
            cx,
        )
    }
    fn members_under(
        members: &[Rc<Row>],
        failed_turn: bool,
        live: bool,
        indent: f32,
        weak: &WeakEntity<ChatView>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let children: Vec<AnyElement> = members
        .iter()
        .map(|member| {
            let chosen = weak
                .read_with(cx, |this, _| this.transcript.member_choice(member.key()))
                .ok()
                .flatten();
            let failed = matches!(&member.kind, RowKind::Work(tool) if tool.failed());
            let open = chosen.unwrap_or(failed_turn && failed);
            let active = live
                && matches!(&member.kind, RowKind::Work(tool) if tool.stage() == ToolStage::Running);
            row_element(member, open, active, indent, weak, window, cx)
        })
        .collect();
        div()
            .flex()
            .flex_col()
            .gap(px(space(SpaceStep::Xs, cx)))
            .children(children)
            .into_any_element()
    }
}

use message::{message_view, notice_view};

#[cfg(feature = "desktop")]
pub(crate) use center::attach_file;

pub(crate) use crate::kagan::chat::view::Place;
pub(crate) use embed::{boxed, shown_threads};
#[cfg(test)]
pub(crate) use kind::cut;

// A thread that starts as a chat holds its first message in the box, where the model, effort and
// mode chips are, instead of having it typed into a terminal.
pub(crate) fn seed(thread: &ThreadId, text: String, cx: &mut App) {
    draft::keep(thread, text, Vec::new(), cx);
}

pub(crate) const CONTEXT: &str = "Chat";

impl ComposerMenu {
    pub(super) fn is_mode(&self, id: &str) -> bool {
        matches!(self, Self::Mode(open) if open == id)
    }
}

// The waiting message the person is rewriting, with its own box and the Enter that saves it.
