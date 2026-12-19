//! Compile-time input modes.
//!
//! The two input states are one engine seen through a mode marker:
//!
//! ```ignore
//! pub type InputState    = InputBaseState<InputMode>;
//! pub type TextareaState = InputBaseState<TextareaMode>;
//! ```
//!
//! A method that only makes sense for one mode lives in that mode's `impl`
//! block, so it does not exist on the other: `InputState` has no `auto_grow`
//! or `soft_wrap`, and `TextareaState` has no `masked`. [`super::LayoutMode`]
//! carries the same distinction at runtime.

/// A single-line text field: the mode of [`crate::base::input::InputState`].
pub struct InputMode;

/// Ordinary multi-line text: the mode of [`crate::base::input::TextareaState`].
pub struct TextareaMode;

mod sealed {
    pub trait Sealed {}
}

/// The closed set of input kinds.
pub trait InputModeKind: sealed::Sealed + Sized + 'static {
    /// Whether this kind of input spans more than one line.
    const MULTI_LINE: bool;
}

impl sealed::Sealed for InputMode {}
impl sealed::Sealed for TextareaMode {}

impl InputModeKind for InputMode {
    const MULTI_LINE: bool = false;
}

impl InputModeKind for TextareaMode {
    const MULTI_LINE: bool = true;
}
