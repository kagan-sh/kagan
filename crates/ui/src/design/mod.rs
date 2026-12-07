//! The one door a view opens for design tokens: spacing, type, fixed sizes, and the colours a
//! view paints. `theme` reads the theme file behind it and is not a second door.

pub(crate) use crate::theme::{
    FOCUS_WIDTH, SpaceScale, SpaceStep, TypeScale, disabled_ink, fixed, palette_tokens, scrim,
    space, theme_summary, token_color,
};
