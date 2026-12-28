use gpui::{
    App, Bounds, ElementId, IntoElement, ParentElement, Pixels, Styled as _, Window, canvas,
};

use crate::base::TextSelectionScopeId;

pub trait ElementExt: ParentElement + Sized {
    fn text_selection_scope(self, scope: TextSelectionScopeId) -> impl IntoElement
    where
        Self: IntoElement,
    {
        crate::base::text_selection::text_selection_scope(scope, self)
    }

    fn contain_text_selection(self, id: impl Into<ElementId>) -> impl IntoElement
    where
        Self: IntoElement,
    {
        crate::base::text_selection::contain_text_selection(id.into(), self)
    }

    fn keep_text_selection(self, id: impl Into<ElementId>) -> Self {
        self.child(crate::base::text_selection::keep_text_selection(id.into()))
    }

    fn on_prepaint<F>(self, callback: F) -> Self
    where
        F: FnOnce(Bounds<Pixels>, &mut Window, &mut App) + 'static,
    {
        self.child(
            canvas(
                move |bounds, window, cx| callback(bounds, window, cx),
                |_, _, _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
    }
}

impl<T: ParentElement> ElementExt for T {}
