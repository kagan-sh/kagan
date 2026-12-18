use gpui::{App, Pixels, px};

mod beyond_window;
mod component_traits;
pub mod global_state;
mod icon;
mod index_path;
mod root;
mod sizing;
mod styled;
mod touch_selection;
mod virtual_list;
mod window_border;
mod window_ext;

pub(crate) mod actions {
    pub use crate::base::actions::*;
}

pub mod button;
pub mod checkbox;
pub mod command;
pub mod dialog;
pub mod highlighter;
pub mod input;
pub mod kbd;
pub mod label;
pub mod list;
pub mod menu;
pub mod message_scroller;
pub mod popover;
pub mod resizable;
pub mod scroll;
pub mod searchable_list;
pub mod select;
pub mod separator;
pub mod sheet;
pub mod skeleton;
pub mod spinner;
pub mod switch;
pub mod text;
pub mod theme;
pub mod tooltip;

pub use crate::base::Root;
pub use crate::base::animation;
pub use crate::base::{
    AxisExt, Edges, ElementExt, FocusTrapElement, InteractiveElementExt, LengthExt,
    OngoingScrollExt, Placement, Side,
};
pub use component_traits::*;
pub use global_state::GlobalState;
pub use icon::*;
pub use index_path::IndexPath;
pub use input::{Rope, RopeExt, RopeLines};
pub use resizable::{
    ResizablePanel, ResizablePanelEvent, ResizablePanelGroup, ResizableState, h_resizable,
    resizable_panel, resize_handle, resize_handle_appearance, v_resizable,
};
pub use styled::*;
pub use theme::*;
pub use virtual_list::{VirtualList, VirtualListScrollHandle, h_virtual_list, v_virtual_list};
pub use window_border::{WindowBorder, window_border, window_corner_radii, window_paddings};
pub use window_ext::WindowExt;

pub const TITLE_BAR_HEIGHT: Pixels = px(34.);

/// Initialize the components.
///
/// You must initialize the components at your application's entry point.
pub fn init(cx: &mut App) {
    theme::init(cx);
    global_state::init(cx);
    root::init(cx);
    crate::base::init(cx);
    input::init(cx);
    sheet::init(cx);
    list::init(cx);
    command::init(cx);
    popover::init(cx);
    menu::init(cx);
    tooltip::init(cx);
}
