mod focus;
mod install;
mod layout;
mod menus;
mod narrow;
mod open_close;
mod pages;
mod panels;
mod prompt;
mod rail;
mod webview;

pub(in crate::tests) use install::{
    ALPHA, BETA, BLANK, PAGES, body, close_surface, height_of, install_blank, install_many,
    install_pages, install_pair, item, manifest, open_surface, run, surfaces, wide, width_of,
    write_plugin,
};
pub(in crate::tests) use layout::{
    focus_page_input, replied, saved, show_thread, terminal_focused,
};
pub(in crate::tests) use narrow::narrow;
pub(in crate::tests) use open_close::{assert_replaced, emit_open};
pub(in crate::tests) use pages::{origin_x, origin_y};
#[cfg(unix)]
pub(in crate::tests) use prompt::{plugin_agent, use_environment, wait_for_plugin};

use crate::tests::kagan::focused_of;
use gpui_kit::{AppContext as _, TestAppContext};

pub(in crate::tests) fn tab_to(
    cx: &mut TestAppContext,
    window: gpui_kit::AnyWindowHandle,
    id: &str,
) {
    for _ in 0..80 {
        if focused_of(cx, window, id) == Some(true) {
            return;
        }
        cx.update_window(window, |_, window, cx| window.focus_next(cx))
            .unwrap();
        cx.run_until_parked();
    }
    panic!("tab did not reach {id}");
}
