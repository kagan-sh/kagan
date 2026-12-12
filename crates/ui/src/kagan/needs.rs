use crate::theme::{SpaceScale as _, SpaceStep, TypeScale as _, space};
use std::collections::BTreeSet;

// What takes the keyboard when the right panels open over the center.
pub(super) enum OverlayFocus {
    Answer(String),
    Panel,
}

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, div, px,
};
use kg_core::{Approval, Workspace};
use kg_domain::{InteractionOption, PendingInteraction, PendingInteractionId, ThreadId, Timestamp};

use super::changes::line;
use super::screen::Side;
use super::{Kagan, Shown, question};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

impl Kagan {
    pub(super) fn render_needs(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        self.sync_ask_drafts(window, cx);
        let weak = cx.weak_entity();
        let approvals: Vec<Approval> = Workspace::global(cx)
            .read(cx)
            .approvals()
            .cloned()
            .collect();
        let mut cards: Vec<AnyElement> = Vec::new();
        let mut held = 0;
        for approval in &approvals {
            if self.holds(&approval.id) {
                held += 1;
            } else {
                cards.push(
                    question::card(question::Question::standalone(approval), &weak, window, cx)
                        .into_any_element(),
                );
            }
        }
        let questions = self.questions.read(cx).questions.clone();
        // Per thread, the permission its chat draws is the first one the list holds; a later one
        // waits behind it and cannot own a focus target of its own.
        let in_place: Vec<&PendingInteraction> = questions
            .iter()
            .filter(|asked| asked.is_permission() && self.drawn_in_a_chat(asked, cx))
            .collect();
        for asked in &questions {
            if !self.pane_question(asked, cx) {
                continue;
            }
            if self.holds(&asked.id) {
                held += 1;
                continue;
            }
            if asked.is_permission() && self.drawn_in_a_chat(asked, cx) {
                // The card is in the dock, where the keyboard is: one row keeps the count and
                // points at it, so the same approval is never drawn twice.
                let here: Vec<&PendingInteraction> = in_place
                    .iter()
                    .copied()
                    .filter(|other| other.thread_id == asked.thread_id)
                    .collect();
                let drawn = here.first().copied().unwrap_or(asked);
                let queue = here.len().saturating_sub(1);
                // One row points at the card, and one row counts the whole queue behind it,
                // whatever its size: no two rows ever say the same number.
                if drawn.id == asked.id {
                    cards.push(Self::waiting_in_chat(true, queue, drawn, window, cx));
                } else if here.get(1).is_some_and(|second| second.id == asked.id) {
                    cards.push(Self::waiting_in_chat(false, queue, drawn, window, cx));
                }
                continue;
            }
            let thread = self
                .record(&asked.thread_id, cx)
                .map_or_else(String::new, |thread| thread.title.clone());
            if asked.is_permission() {
                cards.push(Self::permission_note(
                    thread,
                    &asked.thread_id,
                    asked,
                    &weak,
                    window,
                    cx,
                ));
                continue;
            }
            let (draft, collapsed) = {
                let asks = super::ask_form::global(cx);
                let asks = asks.read(cx);
                (
                    asks.drafts.get(&asked.id).cloned(),
                    asks.collapsed.contains(&asked.id),
                )
            };
            let Some(draft) = draft else {
                continue;
            };
            cards.push(super::ask_card::card(
                asked,
                &draft,
                collapsed,
                &weak,
                super::ask_card::Place::Drawer,
                window,
                cx,
            ));
        }
        let note = (held > 0).then(|| {
            let text = if held == 1 {
                "1 question waits until you stop typing.".to_owned()
            } else {
                format!("{held} questions wait until you stop typing.")
            };
            line("needs-held", text, cx.theme().muted_foreground, cx)
        });
        v_flex()
            .gap_sm(cx)
            .children(note)
            .children(cards)
            .into_any_element()
    }

    // Another thread's permission: how long ago it was asked, then its card.
    fn permission_note(
        thread: String,
        thread_id: &ThreadId,
        asked: &PendingInteraction,
        kagan: &WeakEntity<Kagan>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let caption = div()
            .id(ElementId::Name(
                format!("needs-caption-{}", asked.id.0).into(),
            ))
            .ui_observe_as(Facts::label(
                "Question",
                caption_words(&thread, asked.created_at),
            ))
            .w_full()
            .min_w_0()
            .px(px(space(SpaceStep::Sm, cx)))
            .type_caption(cx)
            .font_family(cx.theme().mono_font_family.clone())
            .text_color(cx.theme().muted_foreground);
        let caption = if thread.is_empty() {
            caption.child(asked_when(asked.created_at))
        } else {
            let kagan = kagan.clone();
            let thread_id = thread_id.clone();
            caption.child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .child(
                        div().flex_1().min_w_0().overflow_hidden().child(
                            crate::design::Button::link(
                                format!("needs-thread-{}", asked.id.0),
                                thread,
                            )
                            .height(crate::design::Height::Row)
                            .on_click(move |_, window, cx| {
                                _ = kagan.update(cx, |kagan, cx| {
                                    kagan.select(thread_id.clone(), window, cx);
                                });
                            }),
                        ),
                    )
                    .child(div().flex_none().child(" · "))
                    .child(div().flex_none().child(asked_when(asked.created_at))),
            )
        };
        v_flex()
            .gap(px(space(SpaceStep::Xs, cx)))
            .child(caption)
            .child(question::card(
                question::Question::thread(asked),
                kagan,
                window,
                cx,
            ))
            .into_any_element()
    }

    pub(super) fn holds(&self, id: &PendingInteractionId) -> bool {
        self.typing && !self.on_screen.contains(id)
    }

    // The drawer keeps the count of an approval the chat already draws, and points at it.
    fn waiting_in_chat(
        drawn: bool,
        behind: usize,
        card: &PendingInteraction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let words = if drawn {
            "Waiting in the chat below".to_owned()
        } else {
            format!("{behind} more waiting")
        };
        // The drawn row and the queue row keep ids of their own, so a row never moves as the
        // queue drains.
        let key = if drawn {
            format!("needs-in-chat-{}", card.id.0)
        } else {
            format!("needs-in-chat-queue-{}", card.id.0)
        };
        let focus = super::tab_stop(window, cx, ElementId::Name(format!("{key}-focus").into()));
        let answer = question::opening_option(&card.options, card.is_permission()).map(|option| {
            let answer = question::answer_focus(&format!("chat-{}", card.id.0), &option.id);
            super::tab_stop(window, cx, ElementId::Name(answer.into()))
        });
        let click = answer.clone();
        let keyed = answer;
        let name = words.clone();
        let title = div()
            .type_body(cx)
            .text_color(cx.theme().muted_foreground)
            .child(words);
        crate::design::Row::new(key, title)
            .build(cx)
            .bg(cx.theme().sidebar)
            .ui_observe_as(Facts {
                focus: Some(focus.clone()),
                ..Facts::button(name)
            })
            .track_focus(&focus)
            .tab_stop(true)
            .on_click(move |_, window, cx| {
                if let Some(card) = click.as_ref() {
                    window.focus(card, cx);
                }
            })
            .on_key_down(move |event, window, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space")
                    && let Some(card) = keyed.as_ref()
                {
                    window.focus(card, cx);
                }
            })
            .into_any_element()
    }

    pub(super) fn waiting_count(&self, cx: &App) -> usize {
        self.waiting(cx).count()
    }

    // The questions the pane draws: every permission, and an ask whose chat is not on screen.
    pub(super) fn pane_count(&self, cx: &App) -> usize {
        Workspace::global(cx).read(cx).approvals().count()
            + self
                .questions
                .read(cx)
                .questions
                .iter()
                .filter(|asked| self.pane_question(asked, cx))
                .count()
    }

    fn pane_question(&self, asked: &PendingInteraction, cx: &App) -> bool {
        asked.is_permission() || !self.drawn_in_a_chat(asked, cx)
    }

    // A question's chat draws the card in the composer, so that card is the one place to answer it.
    fn drawn_in_a_chat(&self, asked: &PendingInteraction, cx: &App) -> bool {
        let center = match self.screen.shown() {
            Shown::Chat(view) => Some(view.read(cx).thread().clone()),
            _ => None,
        };
        crate::kagan::chat::shown_threads(center.as_ref(), cx).contains(&asked.thread_id)
    }

    pub(super) fn announce_questions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let listed = self.questions.read(cx).questions.clone();
        let in_place: BTreeSet<PendingInteractionId> = listed
            .iter()
            .filter(|asked| self.drawn_in_a_chat(asked, cx))
            .map(|asked| asked.id.clone())
            .collect();
        let person: BTreeSet<PendingInteractionId> = {
            let workspace = Workspace::global(cx).read(cx);
            self.waiting(cx)
                .filter(|(id, _, _)| workspace.needs_a_person(id))
                .map(|(id, _, _)| id.clone())
                .filter(|id| !in_place.contains(id))
                .collect()
        };
        // In the list's own order, so per thread the first one is the card the chat draws.
        let fresh: Vec<PendingInteractionId> = listed
            .iter()
            .filter(|asked| in_place.contains(&asked.id) && !self.announced.contains(&asked.id))
            .map(|asked| asked.id.clone())
            .collect();
        self.announced
            .retain(|id| person.contains(id) || in_place.contains(id));
        // An approval's card waits in the dock, where the keyboard is: the drawer selects its
        // Questions tab and the card takes the keyboard on the answer that grants nothing.
        if self.screen.review().is_none() && !self.in_settings() {
            if !fresh.is_empty() {
                self.select_right_tab(crate::kagan::right::Tab::Questions, cx);
            }
            // A queued arrival still points at the card its thread draws, the first one.
            let mut focused: BTreeSet<ThreadId> = BTreeSet::new();
            for id in &fresh {
                let Some(thread) = listed
                    .iter()
                    .find(|asked| &asked.id == id)
                    .map(|asked| asked.thread_id.clone())
                else {
                    continue;
                };
                if !focused.insert(thread.clone()) {
                    continue;
                }
                let drawn = listed
                    .iter()
                    .find(|asked| asked.thread_id == thread && in_place.contains(&asked.id))
                    .map_or_else(|| id.clone(), |asked| asked.id.clone());
                self.focus_approval_card(&drawn, cx);
            }
        }
        // The app brings the panels to the front for a waiting question. Once nothing waits, the
        // ones it drew go again; a panel the person opened for the thread stays.
        if self.screen.drawn_for_question(Side::Right)
            && !self.right.open
            && self.waiting_count(cx) == 0
        {
            self.dismiss_overlay(Side::Right, window, cx);
            return;
        }
        if !self.has_right_content(cx) {
            self.dismiss_overlay(Side::Right, window, cx);
            return;
        }
        // A question that arrives during review or Settings is not announced yet. Leaving them
        // announces it, so it can open the panels then.
        if self.screen.review().is_some() || self.in_settings() {
            return;
        }
        let opening =
            person.iter().any(|id| !self.announced.contains(id)) && !self.desired_panes(cx).right;
        self.announced.extend(person);
        if opening {
            self.select_right_tab(crate::kagan::right::Tab::Questions, cx);
            if !self.screen.drawn(Side::Right) {
                let activation = if self.screen.take_page_question() {
                    super::screen::Activation::Focus
                } else {
                    super::screen::Activation::Quiet
                };
                self.open_question_overlay(activation, window, cx);
            }
        }
    }

    // The dock card's first answer, the one that grants nothing, for a new approval.
    fn focus_approval_card(&mut self, id: &PendingInteractionId, cx: &mut Context<Self>) {
        let asked = self
            .questions
            .read(cx)
            .questions
            .iter()
            .find(|asked| &asked.id == id);
        let Some(option) =
            asked.and_then(|asked| question::opening_option(&asked.options, asked.is_permission()))
        else {
            return;
        };
        let key = question::answer_focus(&format!("chat-{}", id.0), &option.id);
        // The card is drawn later in this frame; the frame after places the keyboard on it.
        self.focus_card_on_paint = Some(key);
        cx.notify();
    }

    // A question drawn for the page closes with Escape; it keeps waiting, so the page stays.
    pub(super) fn close_question_drawer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.screen.drawn_for_question(Side::Right) {
            return false;
        }
        self.dismiss_overlay(Side::Right, window, cx);
        true
    }

    pub(super) fn overlay_focus(&self, cx: &App) -> OverlayFocus {
        self.waiting(cx)
            .filter(|(id, _, _)| !self.holds(id))
            .find_map(|(id, options, permission)| {
                question::opening_option(options, permission)
                    .map(|option| OverlayFocus::Answer(question::answer_focus(&id.0, &option.id)))
            })
            .unwrap_or(OverlayFocus::Panel)
    }

    fn waiting<'a>(
        &'a self,
        cx: &'a App,
    ) -> impl Iterator<Item = (&'a PendingInteractionId, &'a [InteractionOption], bool)> {
        Workspace::global(cx)
            .read(cx)
            .approvals()
            .map(|approval| (&approval.id, approval.options.as_slice(), true))
            .chain(
                self.questions
                    .read(cx)
                    .questions
                    .iter()
                    .map(|asked| (&asked.id, asked.options.as_slice(), asked.fields.is_none())),
            )
    }

    fn waiting_ids(&self, cx: &App) -> BTreeSet<PendingInteractionId> {
        self.waiting(cx).map(|(id, _, _)| id.clone()).collect()
    }

    pub(super) fn typed(&mut self, cx: &mut Context<Self>) {
        self.cancel_build_start();
        if !self.typing {
            self.on_screen = self.waiting_ids(cx);
        }
        self.typing = true;
        self.quiet = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(kg_core::TYPING_QUIET).await;
            _ = this.update(cx, |this, cx| {
                this.typing = false;
                this.on_screen.clear();
                cx.notify();
            });
        });
        cx.notify();
    }
}

fn caption_words(thread: &str, created_at: Timestamp) -> String {
    let age = asked_when(created_at);
    if thread.is_empty() {
        age
    } else {
        format!("{thread} · {age}")
    }
}

fn asked_when(created_at: Timestamp) -> String {
    super::ask_card::asked_when(created_at, super::activity::now())
}
