mod focus;
mod icons;
mod install;
mod layout;
mod menus;
mod narrow;
mod open_close;
mod pages;
mod panels;
mod prompt;
mod rail;
mod toggles;
mod webview;

#[cfg(unix)]
pub(in crate::tests) use crate::tests::kagan::use_environment;
pub(in crate::tests) use crate::tests::plugin::write_plugin;
pub(in crate::tests) use install::{
    ALPHA, BETA, BLANK, PAGES, body, close_surface, height_of, install_blank, install_many,
    install_pages, install_pair, item, manifest, open_surface, run, surfaces, web_panel_shown,
    wide, width_of,
};
pub(in crate::tests) use layout::{
    focus_page_input, replied, saved, show_thread, terminal_focused,
};
pub(in crate::tests) use narrow::narrow;
pub(in crate::tests) use open_close::{assert_replaced, emit_open, emit_open_thread};
pub(in crate::tests) use pages::{origin_x, origin_y};
#[cfg(unix)]
pub(in crate::tests) use prompt::{plugin_agent, wait_for_plugin};
pub(in crate::tests) use webview::web_panel_id;

use crate::tests::kagan::focused_of;
use gpui::{AppContext as _, TestAppContext};
use kg_domain::{Op, PluginId, PluginOp};

fn set_plugin(cx: &mut TestAppContext, enabled: bool) {
    let op = if enabled {
        PluginOp::Enable {
            id: PluginId(ALPHA.into()),
        }
    } else {
        PluginOp::Disable {
            id: PluginId(ALPHA.into()),
        }
    };
    run(cx, Op::Plugin(op)).unwrap();
    cx.run_until_parked();
}

pub(in crate::tests) fn tab_to(cx: &mut TestAppContext, window: gpui::AnyWindowHandle, id: &str) {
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
