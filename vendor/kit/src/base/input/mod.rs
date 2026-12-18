//! Text input: the shared editing engine and the two states built on it.
#![warn(unreachable_pub)]

use gpui::App;

/// Character used by masked editor modes.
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
#[path = "editor/decorations.rs"]
mod decorations;
#[path = "editor/display_map/mod.rs"]
mod display_map;
#[path = "base/element.rs"]
mod element;
#[path = "editor/indent.rs"]
mod indent;
#[path = "base/inline_tokens.rs"]
mod inline_tokens;
mod input;
#[path = "base/kind.rs"]
mod kind;
#[path = "base/layout.rs"]
mod layout;
#[path = "base/long_lines.rs"]
mod long_lines;
#[path = "base/mask_pattern.rs"]
mod mask_pattern;
#[path = "base/mode.rs"]
mod mode;
#[path = "base/movement.rs"]
mod movement;
#[path = "base/native.rs"]
mod native;
#[path = "base/rope_ext.rs"]
mod rope_ext;
mod scrollbar_presentation;
#[path = "editor/search.rs"]
mod search;
#[path = "base/selection.rs"]
mod selection;
#[path = "base/spelling.rs"]
mod spelling;
#[path = "base/state.rs"]
mod state;
#[path = "base/style.rs"]
mod style;
#[path = "base/tab_stops.rs"]
mod tab_stops;
mod textarea;
#[path = "base/token_presentation.rs"]
mod token_presentation;
#[path = "base/touch.rs"]
mod touch;
#[path = "base/undo_manager.rs"]
mod undo_manager;

pub(crate) fn init(cx: &mut App) {
    state::init(cx);
}

pub use crate::base::number_input::{NumberInputEvent, NumberStep};
pub use base::{InputBase, InputContextMenuCapabilities, InputStyles};
pub use blink_cursor::CursorBlink;
pub use cursor::Selection;
pub use decorations::TextDecoration;
pub use display_map::{BufferPoint, DisplayMap, DisplayPoint, WrappingIndent};
pub use indent::TabSize;
pub use inline_tokens::{InlineToken, InlineTokenError, InlineTokenSpan, InputContent};
pub use input::{Input, InputState};
pub use kind::{InputMode, InputModeKind, TextareaExtras, TextareaMode};
pub use mask_pattern::MaskPattern;
#[cfg(target_os = "macos")]
pub use native::set_text_content_type;
pub use native::{NativeMenu, NativeMenuItem};
pub use rope_ext::{InputEdit, Point, Position, RopeExt, RopeLines};
pub use ropey::Rope;
pub use scrollbar_presentation::{EditorScrollbarContext, EditorScrollbarRenderer};
pub use search::{SearchMatcher, SearchSession};
pub use spelling::{CorrectSpelling, LearnSpelling, Misspelling, SpellChecker};
pub use state::*;
pub use style::InputStyle;
pub use textarea::{Textarea, TextareaState};
pub(crate) use token_presentation::InlineTokenPresentation;
pub use token_presentation::{
    InlineTokenClickEvent, InlineTokenClickListener, InlineTokenContext, InlineTokenHoverEvent,
    InlineTokenHoverListener, InlineTokenRenderer,
};
