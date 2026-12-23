use crate::kagan::screen::state::Shown;
use crate::kagan::screen::state::{Activation, Center};
use crate::kagan::{Kagan, ask_form, attention, question, right};
use crate::theme::{SpaceStep, TypeScale as _, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;
use gpui::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use kg_core::Workspace;
use kg_domain::Slot;
use kg_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex};

#[derive(Clone)]
enum PendingFocus {
    Chat(String),
    Drawer(String),
    Panel,
}

struct PendingStrip {
    focus: PendingFocus,
    title: String,
    more: usize,
    ask: bool,
}

impl Kagan {
    fn center_web_panel_shown(&self) -> bool {
        match self.screen.current() {
            Center::Page(_) => true,
            Center::Work(Shown::Chat(_)) => self.slots.replaced.mounted.contains_key(&Slot::Chat),
            Center::Review(_) => self.slots.replaced.mounted.contains_key(&Slot::Review),
            _ => false,
        }
    }

    fn pending_strip(&self, cx: &App) -> Option<PendingStrip> {
        let in_chat = matches!(self.screen.current(), Center::Work(Shown::Chat(_)));
        let thread = self.shown_thread(cx);
        let mut items = Vec::new();
        {
            let workspace = Workspace::global(cx);
            for approval in workspace.read(cx).approvals() {
                let Some(option) = question::opening_option(&approval.options, true) else {
                    continue;
                };
                items.push(PendingStrip {
                    focus: PendingFocus::Drawer(question::answer_focus(&approval.id.0, &option.id)),
                    title: approval.title.clone(),
                    more: 0,
                    ask: false,
                });
            }
        }
        if let Some(thread) = &thread {
            let attention = attention::global(cx);
            let attention = attention.read(cx);
            let collapsed = ask_form::global(cx).read(cx).collapsed.clone();
            for asked in attention
                .questions
                .iter()
                .filter(|asked| &asked.thread_id == thread)
            {
                let ask = !asked.is_permission();
                let focus = match (in_chat, ask) {
                    (true, true) => PendingFocus::Chat(if collapsed.contains(&asked.id) {
                        format!("ask-header-{}", asked.id.0)
                    } else {
                        question::body_id(&asked.id.0)
                    }),
                    (true, false) => question::opening_option(&asked.options, true).map_or(
                        PendingFocus::Panel,
                        |option| {
                            PendingFocus::Chat(question::answer_focus(
                                &format!("chat-{}", asked.id.0),
                                &option.id,
                            ))
                        },
                    ),
                    (false, true) => PendingFocus::Drawer(question::body_id(&asked.id.0)),
                    (false, false) => question::opening_option(&asked.options, true).map_or(
                        PendingFocus::Panel,
                        |option| {
                            PendingFocus::Drawer(question::answer_focus(&asked.id.0, &option.id))
                        },
                    ),
                };
                items.push(PendingStrip {
                    focus,
                    title: asked.title.clone(),
                    more: 0,
                    ask,
                });
            }
        }
        let count = items.len();
        let mut first = items.into_iter().next()?;
        first.more = count - 1;
        Some(first)
    }

    fn show_questions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.select_right_tab(right::Tab::Questions, cx);
        if !self.right_drawn() {
            self.open_question_overlay(Activation::Quiet, window, cx);
        }
    }

    fn focus_pending_strip(
        &mut self,
        focus: PendingFocus,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match focus {
            PendingFocus::Chat(key) => self.focus_card_on_paint = Some(key),
            PendingFocus::Drawer(key) => {
                self.show_questions(window, cx);
                self.focus_card_on_paint = Some(key);
            }
            PendingFocus::Panel => {
                self.show_questions(window, cx);
                self.focus_panel_on_paint = Some(());
            }
        }
        cx.notify();
    }

    pub(in crate::kagan) fn focus_pending_over_web_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.center_web_panel_shown() {
            return false;
        }
        let Some(focus) = self.pending_strip(cx).map(|strip| strip.focus) else {
            return false;
        };
        self.focus_pending_strip(focus, window, cx);
        true
    }

    pub(in crate::kagan) fn approval_strip(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let pending = self.pending_strip(cx)?;
        let focus = crate::design::tab_stop(window, cx, "approval-strip-focus");
        let amber = crate::theme::Tone::Needs.color(cx);
        let name = if pending.ask {
            "Question waiting"
        } else {
            "Approval needed"
        };
        let kind = if pending.ask { "Question" } else { "Approval" };
        let title = if pending.more > 0 {
            format!("{} · {} more waiting", pending.title, pending.more)
        } else {
            pending.title
        };
        let click = pending.focus;
        let keyed = click.clone();
        Some(
            h_flex()
                .id("approval-strip")
                .ui_observe_as(Facts {
                    focus: Some(focus.clone()),
                    value: Some(title.clone().into()),
                    ..Facts::button(name)
                })
                .track_focus(&focus)
                .tab_stop(true)
                .flex_none()
                .w_full()
                .min_w_0()
                .h(px(crate::design::fixed::BAR_HEIGHT))
                .px(px(space(SpaceStep::Lg, cx)))
                .gap(px(space(SpaceStep::Sm, cx)))
                .items_center()
                .border_b_1()
                .border_color(amber.alpha(0.35))
                .bg(amber.alpha(0.10))
                .text_color(cx.theme().foreground)
                .focus(|strip| strip.border_color(cx.theme().ring))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.focus_pending_strip(click.clone(), window, cx);
                }))
                .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                    if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                        this.focus_pending_strip(keyed.clone(), window, cx);
                    }
                }))
                .child(
                    h_flex()
                        .flex_none()
                        .items_center()
                        .gap(px(space(SpaceStep::Xs, cx)))
                        .child(
                            div()
                                .flex_none()
                                .size(px(crate::design::fixed::MARK_SLOT))
                                .rounded_full()
                                .bg(amber),
                        )
                        .child(
                            div()
                                .flex_none()
                                .type_caption(cx)
                                .text_color(amber)
                                .child(kind),
                        ),
                )
                .child(
                    div()
                        .id("approval-strip-title")
                        .ui_observe_as(Facts::label("Waiting", title.clone()))
                        .w_full()
                        .flex_1()
                        .min_w_0()
                        .text_ellipsis()
                        .type_body(cx)
                        .child(title),
                )
                .child(
                    h_flex()
                        .flex_none()
                        .text_color(cx.theme().muted_foreground)
                        .child(Icon::new(IconName::ChevronRight).small()),
                )
                .into_any_element(),
        )
    }
}
