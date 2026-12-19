//! The opacities a view paints with, one name per meaning. An alpha of zero is absence and stays
//! a literal; every other shade is named here.

/// A row's controls at rest, where they are drawn faint, such as a chosen project's.
pub(crate) const FAINT: f32 = 0.55;

/// A control brought to full: the one a hover reveals.
pub(crate) const SHOWN: f32 = 1.;

pub(crate) const DRAGGED: f32 = 0.5;

/// The bar over a folded run of unmodified lines.
pub(crate) const FOLD: f32 = 0.5;

/// A row's own tint: the wash an added or removed line sits on.
pub(crate) const TINT: f32 = 0.10;

/// The gutter's mark over that tint, a shade fainter so the gutter reads apart from the line.
pub(crate) const GUTTER_TINT: f32 = 0.09;

pub(crate) const WORD_TINT: f32 = 0.30;

/// The glow around a chosen program's seal.
pub(crate) const HALO: f32 = 0.14;

/// The needs-you banner's fill, and the amber edge inside it.
pub(crate) const BANNER_FILL: f32 = 0.11;
pub(crate) const BANNER_EDGE: f32 = 0.35;

/// A terminal cursor while its window has no focus: a 1 px outline, not a fill.
pub(crate) const CURSOR_REST: f32 = 0.6;

pub(crate) const DIM_TEXT: f32 = 0.6;

pub(crate) const DRAWER_SCRIM: f32 = 0.30;
pub(crate) const DRAWER_SHADOW: f32 = 0.35;
