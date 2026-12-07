use crate::theme::TypeScale as _;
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
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use kg_core::{Approval, Workspace};
use kg_domain::{InteractionOption, PendingInteraction, PendingInteractionId};

use super::changes::line;
use super::screen::Side;
use super::{Kagan, Shown, question};
use crate::theme::{SpaceStep, space};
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
                cards.push(Self::waiting_in_chat(asked, window, cx));
                continue;
            }
            let thread = self
                .record(&asked.thread_id, cx)
                .map_or_else(String::new, |thread| thread.title.clone());
            let card = if asked.is_permission() {
                question::card(question::Question::thread(asked), &weak, window, cx)
                    .into_any_element()
            } else {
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
                super::ask_card::card(asked, &draft, collapsed, &weak, window, cx)
            };
            cards.push(
                v_flex()
                    .gap_1()
                    .child(
                        div()
                            .type_caption(cx)
                            .text_color(cx.theme().muted_foreground)
                            .child(thread),
                    )
                    .child(card)
                    .into_any_element(),
            );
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
            .gap_2()
            .children(note)
            .children(cards)
            .into_any_element()
    }

    pub(super) fn holds(&self, id: &PendingInteractionId) -> bool {
        self.typing && !self.on_screen.contains(id)
    }

    // The drawer keeps the count of an approval the chat already draws, and points at it.
    fn waiting_in_chat(
        asked: &PendingInteraction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        const WORDS: &str = "Waiting in the chat below";
        let key = format!("needs-in-chat-{}", asked.id.0);
        let focus = super::tab_stop(window, cx, ElementId::Name(format!("{key}-focus").into()));
        let card = question::opening_option(&asked.options, asked.is_permission()).map(|option| {
            let answer = question::answer_focus(&format!("chat-{}", asked.id.0), &option.id);
            super::tab_stop(window, cx, ElementId::Name(answer.into()))
        });
        let ring = cx.theme().ring;
        let click = card.clone();
        let keyed = card.clone();
        h_flex()
            .id(ElementId::Name(key.into()))
            .ui_observe_as(Facts {
                focus: Some(focus.clone()),
                ..Facts::button(WORDS)
            })
            .track_focus(&focus)
            .tab_stop(true)
            .px(px(space(SpaceStep::Sm, cx)))
            .py(px(space(SpaceStep::Xs, cx)))
            .rounded(px(crate::theme::radius(cx)))
            .border_1()
            .border_color(cx.theme().border)
            .text_color(cx.theme().muted_foreground)
            .type_caption(cx)
            .focus_visible(move |row| row.border_color(ring))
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
            .child(WORDS)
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
        let in_place: BTreeSet<PendingInteractionId> = self
            .questions
            .read(cx)
            .questions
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
        let fresh: Vec<PendingInteractionId> = in_place
            .iter()
            .filter(|id| !self.announced.contains(*id))
            .cloned()
            .collect();
        self.announced
            .retain(|id| person.contains(id) || in_place.contains(id));
        // An approval's card waits in the dock, where the keyboard is: the drawer selects its
        // Questions tab and the card takes the keyboard on the answer that grants nothing.
        if self.screen.review().is_none() && !self.in_settings() {
            if !fresh.is_empty() {
                self.select_right_tab(crate::kagan::right::Tab::Questions, cx);
            }
            for id in &fresh {
                self.focus_approval_card(id, cx);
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
                self.open_question_overlay(window, cx);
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
