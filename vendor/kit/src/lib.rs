#![allow(
    clippy::style,
    clippy::type_complexity,
    clippy::almost_complete_range,
    clippy::arc_with_non_send_sync,
    clippy::borrowed_box,
    clippy::let_underscore_future,
    clippy::manual_is_multiple_of,
    clippy::map_entry,
    clippy::module_inception,
    clippy::non_canonical_partial_ord_impl,
    clippy::reversed_empty_ranges,
    clippy::single_range_in_vec_init,
    clippy::useless_conversion,
    reason = "vendored upstream code keeps gpui-kit's workspace lint allowances and is not rewritten"
)]

//! kagan's vendored subset of GPUI Kit: base, component and the bundled icons.

pub mod base;
pub mod component;
pub mod icons;

pub use icons::{IconName, IconNamed};

/// Initialize the vendored base and component layers.
pub fn init(cx: &mut gpui::App) {
    component::init(cx);
}
