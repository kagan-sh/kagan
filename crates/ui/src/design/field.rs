use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, ElementId, Entity, Focusable as _, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    px,
};
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use kg_kit::component::{FocusableExt as _, Icon, Sizable as _, Size, h_flex, v_flex};

use super::{SpaceStep, TypeScale as _, fixed, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

/// The label column of the inline form.
pub(crate) const FORM_LABEL: f32 = 80.;

// The one line under a field: what it takes, or what is wrong with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FieldNote {
    Help(SharedString),
    Error(SharedString),
}

impl FieldNote {
    fn text(&self) -> &str {
        match self {
            Self::Help(text) | Self::Error(text) => text,
        }
    }

    fn is_error(&self) -> bool {
        matches!(self, Self::Error(_))
    }
}

/// A labelled field: label at body size, frame at the one radius, note at caption size.
///
/// The body must draw no border of its own (`Input::bordered(false)`), so the frame is the only
/// hairline and the focus ring paints outside it without moving the text.
pub(crate) struct Field {
    id: SharedString,
    label: Option<SharedString>,
    note: Option<FieldNote>,
    focused: bool,
    invalid: bool,
    quiet: bool,
    facts: Option<Facts>,
}

impl Field {
    pub(crate) fn new(id: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: None,
            note: None,
            focused: false,
            invalid: false,
            quiet: false,
            facts: None,
        }
    }

    pub(crate) fn quiet(mut self) -> Self {
        self.quiet = true;
        self
    }

    pub(crate) fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub(crate) fn note(mut self, note: FieldNote) -> Self {
        self.note = Some(note);
        self
    }

    pub(crate) fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    pub(crate) fn invalid(mut self, invalid: bool) -> Self {
        self.invalid = invalid;
        self
    }

    pub(crate) fn facts(mut self, facts: Facts) -> Self {
        self.facts = Some(facts);
        self
    }

    /// The field's column: its label, its frame around `body`, and its note.
    pub(crate) fn render(self, body: impl IntoElement, cx: &App) -> AnyElement {
        let label = self.label.map(|label| {
            div()
                .id(ElementId::Name(format!("{}-label", self.id).into()))
                .ui_observe_as(Facts::label(label.clone(), label.clone()))
                .type_body(cx)
                .text_color(cx.theme().foreground)
                .child(label)
        });
        let note = self.note.map(|note| {
            let color = if note.is_error() {
                cx.theme().danger
            } else {
                cx.theme().muted_foreground
            };
            let text = SharedString::from(note.text());
            div()
                .id(ElementId::Name(format!("{}-note", self.id).into()))
                .ui_observe_as(Facts::label(text.clone(), text.clone()))
                .type_caption(cx)
                .text_color(color)
                .child(text)
        });
        let focused_edge = if self.quiet {
            cx.theme().muted_foreground
        } else {
            cx.theme().ring
        };
        let radius = cx.theme().radius;
        // The frame is drawn over the body, so its hairline never adds to the control's height:
        // every field is the form's 32, and focus never reflows the text by a pixel.
        let frame = div()
            .id(ElementId::Name(self.id.clone()))
            .relative()
            .w_full()
            .rounded(radius)
            .child(body)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .rounded(radius)
                    .when(self.focused, gpui::Styled::border_2)
                    .when(!self.focused, gpui::Styled::border_1)
                    .border_color(if self.invalid {
                        cx.theme().danger
                    } else if self.focused {
                        focused_edge
                    } else {
                        cx.theme().border
                    }),
            );
        let frame = match self.facts {
            Some(facts) => frame.ui_observe_as(facts).into_any_element(),
            None => frame.into_any_element(),
        };
        v_flex()
            .w_full()
            .gap(px(space(SpaceStep::Sm, cx)))
            .children(label)
            .child(frame)
            .children(note)
            .into_any_element()
    }
}

/// The kit's input with no horizontal inset, so its text starts where the page's spine does.
///
/// The kit insets a Medium input by 10 points on each side, which on a page whose title, words
/// and text all start at one x draws three left edges. A page that draws its own frame calls
/// this inside it.
pub(crate) fn flush_input(state: &Entity<InputState>) -> Input {
    Input::new(state).bordered(false).focus_ring(false).px_0()
}

/// The kit's body editor with no inset, for text that sits straight on the page's spine.
///
/// The kit gives a multi-line editor an inset of its own size on every render; the wrapper gives
/// the same inset back on both sides, so the first ink starts on the spine and the width holds.
pub(crate) fn flush_body(state: &Entity<TextareaState>, cx: &App) -> gpui::Div {
    let size = Size::Small;
    let inset = size.input_px();
    div().ml(-inset).mr(-inset).child(
        Textarea::new(state)
            .with_size(size)
            .bordered(false)
            .appearance(false)
            .px_0()
            .text_size(px(crate::theme::type_body(cx))),
    )
}

/// A search field: the one field, a magnifier, and a 24-point slot that clears the text.
///
/// Escape that clears and then closes belongs to the layer the field sits in, because only that
/// layer knows what closing means.
pub(crate) fn search_field(
    id: &str,
    name: impl Into<SharedString>,
    state: &Entity<InputState>,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let focused = state.focus_handle(cx).is_focused(window);
    let muted = cx.theme().muted_foreground;
    let clear = (!state.read(cx).value().is_empty()).then(|| clear_control(id, state, muted, cx));
    let mut input = Input::new(state)
        .id(ElementId::Name(format!("{id}-input").into()))
        .appearance(false)
        .bordered(false)
        .focus_ring(false)
        .text_size(px(crate::theme::type_body(cx)))
        .min_h(px(fixed::FORM_CONTROL_HEIGHT))
        .prefix(
            Icon::new(kg_kit::icons::IconName::Search)
                .with_size(px(16.))
                .text_color(muted),
        );
    if let Some(clear) = clear {
        input = input.suffix(clear);
    }
    Field::new(id)
        .quiet()
        .facts(Facts::input(name, state, cx))
        .focused(focused)
        .render(input, cx)
}

fn clear_control(id: &str, state: &Entity<InputState>, muted: gpui::Hsla, cx: &App) -> AnyElement {
    let focus = state.focus_handle(cx);
    let state = state.clone();
    h_flex()
        .id(ElementId::Name(format!("{id}-clear").into()))
        .ui_observe_as(Facts::button("Clear search"))
        .h(px(fixed::FORM_CONTROL_HEIGHT))
        .w(px(24.))
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded(cx.theme().radius)
        .cursor_pointer()
        .hover(|clear| clear.bg(cx.theme().muted))
        .child(
            Icon::new(kg_kit::icons::IconName::X)
                .with_size(px(16.))
                .text_color(muted),
        )
        .on_click(move |_, window, cx| {
            // `set_value` writes silently, and the list behind the field redraws on the change.
            state.update(cx, |state, cx| {
                state.set_value("", window, cx);
                cx.emit(InputEvent::Change);
            });
            window.focus(&focus, cx);
        })
        .into_any_element()
}

/// The shared inline form: a label column, a field per row, and the form's own actions at the
/// right end of its footer.
pub(crate) fn inline_form(
    id: &str,
    rows: Vec<(&'static str, AnyElement)>,
    actions: Vec<AnyElement>,
    cx: &App,
) -> AnyElement {
    let label_width = FORM_LABEL;
    let rows = rows.into_iter().map(|(label, field)| {
        h_flex()
            .w_full()
            .items_start()
            .gap(px(space(SpaceStep::Lg, cx)))
            .child(
                div()
                    .w(px(label_width))
                    .flex_shrink_0()
                    .pt(px(space(SpaceStep::Xs, cx)))
                    .type_body(cx)
                    .text_color(cx.theme().foreground)
                    .child(label),
            )
            .child(div().flex_1().min_w_0().child(field))
    });
    v_flex()
        .id(ElementId::Name(id.into()))
        .ui_container()
        .w_full()
        .gap(px(space(SpaceStep::Md, cx)))
        .children(rows)
        .child(
            h_flex()
                .w_full()
                .justify_end()
                .gap(px(space(SpaceStep::Sm, cx)))
                .children(actions),
        )
        .into_any_element()
}
