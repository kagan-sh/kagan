use std::rc::Rc;

use gpui::{AnyElement, App, IntoElement, WeakEntity, Window};
use kg_core::Approval;
#[cfg(test)]
use kg_domain::{InteractionOption, OptionRole};
use kg_domain::{PendingInteraction, PendingInteractionId, ThreadId};

use super::Kagan;

pub(crate) use kg_ui_shared::approval::{
    CardStyle, Failed, Question, answer_focus, body_id, card_chrome, number_key, opening_option,
};
#[cfg(test)]
pub(crate) use kg_ui_shared::approval::{Fill, answers, ordered};

pub(super) fn standalone(approval: &Approval) -> Question {
    Question::from_parts(
        approval.id.clone(),
        approval.title.clone(),
        approval.detail.clone(),
        approval.options.clone(),
    )
}

pub(super) fn failed(kagan: &WeakEntity<Kagan>) -> Failed {
    let kagan = kagan.clone();
    Rc::new(move |cx, text| {
        _ = kagan.update(cx, |kagan, cx| {
            kagan.note = Some(text.into());
            cx.notify();
        });
    })
}

fn responder() -> kg_ui_shared::approval::Respond {
    Rc::new(
        |thread: Option<ThreadId>,
         id: PendingInteractionId,
         option: String,
         failed: &Failed,
         input: kg_ui_shared::approval::AnswerInput<'_>,
         cx: &mut App| {
            let failed = Rc::clone(failed);
            let action = match input {
                kg_ui_shared::approval::AnswerInput::Click(event) => {
                    crate::kagan::PersonAction::from_click(event)
                }
                kg_ui_shared::approval::AnswerInput::Key(event) => {
                    crate::kagan::PersonAction::from_key(event)
                }
            };
            let Some(action) = action else {
                return;
            };
            let client = crate::HostClient::global(cx);
            let answered = match thread {
                Some(thread) => client.answer(
                    &thread,
                    id,
                    option,
                    std::collections::BTreeMap::new(),
                    action,
                    cx,
                ),
                None => client.answer_standalone(id, option, action, cx),
            };
            cx.spawn(async move |cx| {
                if let Err(error) = answered.await {
                    cx.update(|cx| failed(cx, format!("Could not answer: {error}")));
                }
            })
            .detach();
        },
    )
}

pub(super) fn card(
    question: Question,
    kagan: &WeakEntity<Kagan>,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    kg_ui_shared::approval::card(question, &failed(kagan), &responder(), window, cx)
}

pub(super) fn permission_card(
    asked: &PendingInteraction,
    detail: Option<AnyElement>,
    failed: &Failed,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    kg_ui_shared::approval::permission_card(asked, detail, failed, &responder(), window, cx)
}

#[cfg(test)]
#[path = "question_test.rs"]
mod tests;
