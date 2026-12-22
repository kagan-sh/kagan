use gpui::{EventEmitter, WeakEntity};
use kg_domain::OpResult;

pub(crate) enum TerminalEvent {
    Typed,
    Copied(String),
    OpenLink(String),
}

pub(crate) fn share_copy(
    result: Result<OpResult, kg_domain::OpError>,
    view: &WeakEntity<impl EventEmitter<TerminalEvent>>,
    cx: &mut gpui::AsyncApp,
) {
    if let Ok(OpResult::Text(text)) = result
        && !text.is_empty()
    {
        let _ = view.update(cx, |_, cx| cx.emit(TerminalEvent::Copied(text)));
    }
}
