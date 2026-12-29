use gpui::{App, Global};

/// Width at or below which a shell draws its compact layout.
pub const COMPACT_MAX_WIDTH: f32 = 599.;
/// Width at or above which a shell draws its regular layout.
pub const REGULAR_MIN_WIDTH: f32 = COMPACT_MAX_WIDTH + 1.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutClass {
    Compact,
    Regular,
}

impl LayoutClass {
    #[must_use]
    pub fn from_width(width: f32) -> Self {
        if width <= COMPACT_MAX_WIDTH {
            Self::Compact
        } else {
            Self::Regular
        }
    }
}

impl Default for LayoutClass {
    fn default() -> Self {
        Self::from_width(REGULAR_MIN_WIDTH)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SafeArea {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

impl SafeArea {
    pub const ZERO: Self = Self::new(0., 0., 0., 0.);

    #[must_use]
    pub const fn new(top: f32, right: f32, bottom: f32, left: f32) -> Self {
        Self {
            top,
            right,
            bottom,
            left,
        }
    }
}

impl Default for SafeArea {
    fn default() -> Self {
        Self::ZERO
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeyboardInset {
    pub height: f32,
    pub visible: bool,
}

impl KeyboardInset {
    pub const HIDDEN: Self = Self::new(0.);

    #[must_use]
    pub const fn new(height: f32) -> Self {
        Self {
            height,
            visible: height > 0.,
        }
    }
}

impl Default for KeyboardInset {
    fn default() -> Self {
        Self::HIDDEN
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerMode {
    Hover,
    Touch,
}

impl Default for PointerMode {
    fn default() -> Self {
        if cfg!(feature = "desktop") {
            Self::Hover
        } else {
            Self::Touch
        }
    }
}

struct PointerModeToken(PointerMode);

impl Global for PointerModeToken {}

pub(crate) fn pointer_mode(cx: &App) -> PointerMode {
    cx.try_global::<PointerModeToken>()
        .map_or_else(PointerMode::default, |token| token.0)
}

#[cfg(test)]
#[path = "layout_test.rs"]
mod tests;
