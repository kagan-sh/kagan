use gpui::App;

mod context_menu;
mod dropdown_menu;
mod menu_item;
mod popup_menu;

pub use context_menu::{ContextMenu, ContextMenuExt, ContextMenuState, ShowContextMenu};
pub(crate) use context_menu::{ContextMenuOverlay, show_input_menu};
pub use dropdown_menu::DropdownMenuPopover;
pub use popup_menu::{PopupMenu, PopupMenuItem};

pub(crate) fn init(cx: &mut App) {
    context_menu::init(cx);
    popup_menu::init(cx);
}
