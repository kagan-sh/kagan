//! The one line under a composer, and what its tone means.

use gpui::{
    AnyElement, App, ElementId, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, px,
};
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::tooltip::Tooltip;

use super::{SpaceStep, TypeScale as _, alpha, space};

/// What a composer note tells the person.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tone {
    /// What the box takes, or what the picked command asks for.
    Hint,
    /// Something the person must do, or know, before the box sends.
    Needs,
    /// A real failure.
    Failed,
}

impl Tone {
    /// The word a reader hears beside the note.
    pub(crate) fn word(self) -> &'static str {
        match self {
            Self::Hint => "Hint",
            Self::Needs => "Needs",
            Self::Failed => "Failed",
        }
    }

    fn color(self, cx: &App) -> Hsla {
        match self {
            Self::Hint => cx.theme().muted_foreground,
            Self::Needs => cx.theme().warning,
            Self::Failed => cx.theme().danger,
        }
    }
}

pub(crate) fn warning_surface(cx: &App) -> (Hsla, Hsla) {
    (
        cx.theme().warning.opacity(alpha::BANNER_FILL),
        cx.theme().warning.opacity(alpha::BANNER_EDGE),
    )
}

/// One line under the composer, in one tone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ComposerNote {
    tone: Tone,
    text: SharedString,
}

impl ComposerNote {
    pub(crate) fn hint(text: impl Into<SharedString>) -> Self {
        Self::with(Tone::Hint, text)
    }

    pub(crate) fn needs(text: impl Into<SharedString>) -> Self {
        Self::with(Tone::Needs, text)
    }

    pub(crate) fn failed(text: impl Into<SharedString>) -> Self {
        Self::with(Tone::Failed, text)
    }

    fn with(tone: Tone, text: impl Into<SharedString>) -> Self {
        Self {
            tone,
            text: text.into(),
        }
    }

    pub(crate) fn tone(&self) -> Tone {
        self.tone
    }

    pub(crate) fn text(&self) -> &str {
        &self.text
    }
}

/// The note's one line, in its tone, cut to its width with the whole of it in its tooltip.
pub(crate) fn line(id: &str, note: &ComposerNote, cx: &App) -> AnyElement {
    let tip = note.text.clone();
    div()
        .id(ElementId::Name(id.to_owned().into()))
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        .px(px(space(SpaceStep::Sm, cx)))
        .py(px(space(SpaceStep::Xs, cx)))
        .w_full()
        .min_w_0()
        .text_ellipsis()
        .type_caption(cx)
        .text_color(note.tone.color(cx))
        .child(note.text.clone())
        .into_any_element()
}
