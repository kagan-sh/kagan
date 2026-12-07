use crate::theme::TypeScale as _;
use std::collections::BTreeSet;

// What takes the keyboard when the right panels open over the center.
pub(super) enum OverlayFocus {
    Answer(String),
    Panel,
}

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::v_flex;
use gpui_kit::{
    AnyElement, App, Context, IntoElement, ParentElement as _, Styled as _, Window, div,
};
use kg_core::{Approval, Workspace};
use kg_domain::{InteractionOption, PendingInteraction, PendingInteractionId};

use super::changes::line;
use super::screen::Side;
use super::{Kagan, Shown, question};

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
        self.announced.retain(|id| person.contains(id));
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
