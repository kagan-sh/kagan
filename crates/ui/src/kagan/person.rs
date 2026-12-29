use std::cell::Cell;

use gpui::{Action, ClickEvent, KeyDownEvent};

use crate::synthetic;

thread_local! {
    static DIRECT_HANDLER: Cell<u32> = const { Cell::new(0) };
}

pub(crate) struct PersonAction(());

struct DirectGuard;

impl Drop for DirectGuard {
    fn drop(&mut self) {
        DIRECT_HANDLER.with(|depth| depth.set(depth.get().saturating_sub(1)));
    }
}

impl PersonAction {
    fn allowed() -> Option<Self> {
        if synthetic::is_synthetic() {
            synthetic::mark_person_blocked();
            return None;
        }
        Some(Self(()))
    }

    pub(in crate::kagan) fn from_click(_: &ClickEvent) -> Option<Self> {
        Self::allowed()
    }

    pub(in crate::kagan) fn from_key(_: &KeyDownEvent) -> Option<Self> {
        Self::allowed()
    }

    pub(in crate::kagan) fn from_action<A: Action>(_: &A) -> Option<Self> {
        Self::allowed()
    }

    #[cfg(test)]
    fn in_direct_handler() -> Option<Self> {
        if DIRECT_HANDLER.with(Cell::get) == 0 {
            return None;
        }
        Self::allowed()
    }
}

pub(in crate::kagan) fn direct<R>(run: impl FnOnce(PersonAction) -> R) -> Option<R> {
    let action = PersonAction::allowed()?;
    DIRECT_HANDLER.with(|depth| depth.set(depth.get().saturating_add(1)));
    let _guard = DirectGuard;
    Some(run(action))
}

#[cfg(any(test, feature = "test"))]
pub(crate) fn test_person_action() -> PersonAction {
    PersonAction(())
}

#[cfg(test)]
pub(crate) fn spawn_deferred_person_op(
    cx: &mut gpui::App,
    op: kg_domain::Op,
) -> gpui::Task<Result<kg_domain::OpResult, kg_domain::OpError>> {
    cx.spawn(async move |cx| {
        let Some(action) = PersonAction::in_direct_handler() else {
            return Err(kg_domain::OpError::Invalid(
                kg_domain::UI_PERSON_ONLY.into(),
            ));
        };
        cx.update(|cx| crate::kagan::dispatch::send_person_only(op, action, cx))
            .await
    })
}

#[cfg(test)]
pub(crate) fn next_frame_person_op(
    window: &mut gpui::Window,
    op: kg_domain::Op,
) -> async_channel::Receiver<Result<kg_domain::OpResult, kg_domain::OpError>> {
    let (sender, receiver) = async_channel::bounded(1);
    window.on_next_frame(move |_, cx| {
        let Some(action) = PersonAction::in_direct_handler() else {
            let _ = sender.try_send(Err(kg_domain::OpError::Invalid(
                kg_domain::UI_PERSON_ONLY.into(),
            )));
            return;
        };
        let task = crate::kagan::dispatch::send_person_only(op, action, cx);
        cx.spawn(async move |_| {
            let _ = sender.try_send(task.await).ok();
        })
        .detach();
    });
    receiver
}
