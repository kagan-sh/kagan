//! The one door a view opens for design tokens: spacing, type, fixed sizes, and the colours a
//! view paints. `theme` reads the theme file behind it and is not a second door.

pub(crate) use crate::theme::{
    FOCUS_WIDTH, SpaceScale, SpaceStep, TypeScale, disabled_ink, fixed, palette_tokens, scrim,
    space, theme_summary, token_color,
};

pub(crate) mod overlay;
pub(crate) mod popover;

/// How much of a toast's message is drawn before its word-boundary cut: 320 points less its
/// insets and close control hold about this many characters of body text.
pub(crate) const TOAST_TEXT: usize = 36;

/// The gallery page's own columns: page geometry, not a theme size.
pub(crate) mod gallery {
    /// A row's label column.
    pub(crate) const LABEL: f32 = 80.;
    /// A swatch's box, and the wider column the token names need.
    pub(crate) const SWATCH: f32 = 120.;
}
