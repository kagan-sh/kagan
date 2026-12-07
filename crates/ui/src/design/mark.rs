//! The 16 px status mark a thread row leads with.

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div,
};

use crate::theme::Tone;
use crate::ui_observe::UiObserveExt as _;

/// A thread's state as a mark, in the leading slot of its row.
pub(crate) struct Mark {
    id: String,
    tone: Tone,
}

impl Mark {
    pub(crate) fn new(id: impl Into<String>, tone: Tone) -> Self {
        Self {
            id: id.into(),
            tone,
        }
    }

    pub(crate) fn build(self, cx: &App) -> AnyElement {
        let word = self.tone.word();
        div()
            .id(ElementId::Name(format!("thread-mark-{}", self.id).into()))
            .size_4()
            .flex()
            .flex_shrink_0()
            .justify_center()
            .items_center()
            .aria_label(word)
            .tooltip(move |window, cx| Tooltip::new(word).build(window, cx))
            .child(self.tone.mark(cx))
            .ui_container()
            .into_any_element()
    }
}
