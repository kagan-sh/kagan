use crate::kagan::ask_form::{self, Draft};
use crate::kagan::question::Failed;
use gpui::{App, FocusHandle, Focusable as _, Window};
use kg_domain::{InteractionOption, PendingInteraction, PendingInteractionId};
use std::rc::Rc;

pub(super) fn ready_to_send(draft: &Draft, cx: &App) -> bool {
    draft.choice.as_ref().is_some_and(|choice| {
        choice != InteractionOption::OTHER || !ask_form::other_text(draft, cx).trim().is_empty()
    })
}

pub(super) fn picked(id: &PendingInteractionId, cx: &App) -> Option<String> {
    ask_form::global(cx).read(cx).drafts.get(id)?.choice.clone()
}

pub(super) fn choose(
    id: &PendingInteractionId,
    choice: &str,
    body: &FocusHandle,
    window: &mut Window,
    cx: &mut App,
) {
    let asks = ask_form::global(cx);
    let target = asks.update(cx, |asks, cx| {
        let draft = asks.drafts.get_mut(id)?;
        draft.clear_errors();
        draft.choice = Some(choice.to_owned());
        let focus = if choice == InteractionOption::OTHER {
            draft
                .other
                .as_ref()
                .map(|input| input.focus_handle(cx).tab_stop(true))
        } else {
            None
        };
        cx.notify();
        focus
    });
    let target = target.unwrap_or_else(|| body.clone());
    window.defer(cx, move |window, cx| window.focus(&target, cx));
}

pub(super) fn collapse(id: &PendingInteractionId, cx: &mut App) -> bool {
    ask_form::global(cx).update(cx, |asks, cx| {
        let collapsed = asks.collapsed.insert(id.clone());
        if collapsed {
            cx.notify();
        }
        collapsed
    })
}

pub(super) fn toggle(id: &PendingInteractionId, cx: &mut App) -> bool {
    ask_form::global(cx).update(cx, |asks, cx| {
        let open = if asks.collapsed.remove(id) {
            true
        } else {
            asks.collapsed.insert(id.clone());
            false
        };
        cx.notify();
        open
    })
}

pub(super) fn send(asked: &PendingInteraction, action: &crate::kagan::PersonAction, cx: &mut App) {
    let draft = ask_form::global(cx).read(cx).drafts.get(&asked.id).cloned();
    let Some(draft) = draft else {
        return;
    };
    let Some(choice) = draft.choice.clone() else {
        return;
    };
    if !ready_to_send(&draft, cx) {
        return;
    }
    ask_form::answer_with_fields(&asked.thread_id, asked, choice, &draft, action, cx);
}

pub(super) fn dismiss(
    asked: &PendingInteraction,
    failed: &Failed,
    action: &crate::kagan::PersonAction,
    cx: &mut App,
) {
    let cancelled = crate::HostClient::global(cx).cancel_question(
        &asked.thread_id,
        asked.id.clone(),
        action,
        cx,
    );
    let failed = Rc::clone(failed);
    cx.spawn(async move |cx| {
        if let Err(error) = cancelled.await {
            cx.update(|cx| failed(cx, format!("Could not cancel: {error}")));
        }
    })
    .detach();
}
