use gpui::{Entity, EventEmitter};
use kg_domain::OpResult;

pub(crate) struct Typed;

pub(crate) enum TerminalEvent {
    Copied(String),
    OpenLink(String),
}

pub(crate) fn share_copy(
    result: Result<OpResult, kg_domain::OpError>,
    view: &Entity<impl EventEmitter<TerminalEvent>>,
    cx: &mut gpui::AsyncApp,
) {
    if let Ok(OpResult::Text(text)) = result
        && !text.is_empty()
    {
        view.update(cx, |_, cx| cx.emit(TerminalEvent::Copied(text)));
    }
}
