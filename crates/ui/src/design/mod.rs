//! The one door a view opens for design tokens: spacing, type, fixed sizes, and the colours a
//! view paints. `theme` reads the theme file behind it and is not a second door.

pub(crate) use crate::theme::{
    FOCUS_WIDTH, SpaceScale, SpaceStep, TypeScale, disabled_ink, fixed, palette_tokens, radius,
    scrim, sky, space, theme_summary, token_color,
};

mod icon_button;
mod mark;
pub(crate) mod overlay;
mod page;
pub(crate) mod popover;
mod row;

pub(crate) use icon_button::IconButton;
pub(crate) use mark::Mark;
pub(crate) use page::{Empty, PageClose, PageHeader};
pub(crate) use row::Row;

/// A control's own label at body size, so a kit button never falls back to its 14 pt `text_sm`.
pub(crate) fn control_label(
    text: impl Into<gpui_kit::SharedString>,
    cx: &gpui_kit::App,
) -> gpui_kit::Div {
    use gpui_kit::{ParentElement as _, Styled as _};
    gpui_kit::div()
        .text_size(gpui_kit::px(crate::theme::type_body(cx)))
        .child(text.into())
}

/// A one-line row in a menu or a layer.
pub(crate) const ROW_ONE_LINE: f32 = 28.;
/// A row that holds a name over its description.
pub(crate) const ROW_TWO_LINE: f32 = 44.;

/// How much of a toast's message is drawn before its word-boundary cut: 320 points less its
/// insets and close control hold about this many bytes of body text, which is what `chat::cut`
/// compares.
pub(crate) const TOAST_TEXT: usize = 36;

/// The gallery page's own columns: page geometry, not a theme size.
pub(crate) mod gallery {
    /// A row's label column.
    pub(crate) const LABEL: f32 = 80.;
    /// A swatch's box, and the wider column the token names need.
    pub(crate) const SWATCH: f32 = 120.;
}
