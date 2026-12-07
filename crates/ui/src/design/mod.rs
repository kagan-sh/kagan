//! The one door a view opens for design tokens: spacing, type, fixed sizes, and the colours a
//! view paints. `theme` reads the theme file behind it and is not a second door.

pub(crate) use crate::theme::{
    FOCUS_WIDTH, SpaceScale, SpaceStep, TypeScale, disabled_ink, fixed, palette_tokens, scrim,
    space, theme_summary, token_color,
};

mod icon_button;
mod mark;
mod row;

pub(crate) use icon_button::IconButton;
pub(crate) use mark::Mark;
pub(crate) use row::Row;

/// The gallery page's own columns: page geometry, not a theme size.
pub(crate) mod gallery {
    /// A row's label column.
    pub(crate) const LABEL: f32 = 80.;
    /// A swatch's box, and the wider column the token names need.
    pub(crate) const SWATCH: f32 = 120.;
}
