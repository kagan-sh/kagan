mod document;
mod format;
mod inline;
mod inline_flow;
mod markdown_ext;
mod node;
pub(crate) mod selection;
mod selection_adapter;
mod state;
mod style;
mod text_view;
mod utils;

use gpui::App;
pub use markdown_ext::*;
pub use node::{CodeBlock, TableData};
pub use state::*;
pub use style::*;
pub use text_view::*;

pub(crate) fn init(cx: &mut App) {
    inline::init(cx);
    state::init(cx);
}
