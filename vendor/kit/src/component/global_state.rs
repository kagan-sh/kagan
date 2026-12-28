use gpui::App;

pub use crate::base::GlobalState;

pub(crate) fn init(cx: &mut App) {
    GlobalState::init(cx);
}
