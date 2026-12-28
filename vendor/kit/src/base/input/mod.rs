#![warn(unreachable_pub)]

use gpui::App;

pub(crate) const MASK_CHAR: char = '•';

#[path = "base/a11y_text.rs"]
pub(crate) mod a11y_text;
mod base;
#[path = "base/blink_cursor.rs"]
pub(crate) mod blink_cursor;
#[path = "base/change.rs"]
mod change;
#[path = "base/cursor.rs"]
mod cursor;
#[path = "editor/display_map/mod.rs"]
mod display_map;
#[path = "base/element.rs"]
mod element;
mod input;
#[path = "base/kind.rs"]
mod kind;
#[path = "base/layout.rs"]
mod layout;
#[path = "base/mode.rs"]
mod mode;
#[path = "base/movement.rs"]
mod movement;
#[path = "base/native.rs"]
mod native;
#[path = "base/rope_ext.rs"]
mod rope_ext;
mod scrollbar_presentation;
#[path = "base/selection.rs"]
mod selection;
#[path = "base/state.rs"]
mod state;
#[path = "base/style.rs"]
mod style;
mod textarea;
#[path = "base/undo_manager.rs"]
mod undo_manager;

pub(crate) fn init(cx: &mut App) {
    state::init(cx);
}

pub use base::{InputBase, InputContextMenuCapabilities, InputStyles};
pub use blink_cursor::CursorBlink;
pub use cursor::Selection;
pub use display_map::{BufferPoint, DisplayMap, DisplayPoint, WrappingIndent};
pub use input::{Input, InputState};
pub use kind::{InputMode, InputModeKind, TextareaMode};
pub use mode::TabSize;
pub use native::{NativeMenu, NativeMenuItem};
pub use rope_ext::{InputEdit, Point, Position, RopeExt, RopeLines};
pub use ropey::Rope;
pub use scrollbar_presentation::{EditorScrollbarContext, EditorScrollbarRenderer};
pub use state::*;
pub use style::InputStyle;
pub use textarea::{Textarea, TextareaState};
