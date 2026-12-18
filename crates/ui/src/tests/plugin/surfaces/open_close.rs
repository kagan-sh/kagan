use crate::kagan::SurfaceCommit;
use gpui::{AnyWindowHandle, AppContext as _, InputEvent as _, TestAppContext, Window};
use kg_core::Workspace;
use kg_domain::{OpResult, PluginId, SurfaceItem, SurfaceOp, SurfacePlacement};
use serde_json::json;

use super::{
    BLANK, body, install_blank, install_pair, item, open_surface, replied, saved, show_thread,
    surfaces, terminal_focused, web_panel_id, web_panel_shown, wide,
};
use crate::tests::kagan::{
    click, focused_of, label, open_with_plugins_then, press_key, run_shell, shows, thread_record,
    wait_until,
};

const ALPHA: &str = "dev.test.alpha";

pub(in crate::tests) fn read_list(
    kagan: &gpui::Entity<crate::kagan::Kagan>,
    window: &mut Window,
    cx: &mut gpui::App,
) -> Vec<SurfaceItem> {
    let step = kagan
        .update(cx, |kagan, cx| {
            kagan.commit(SurfaceOp::List, None, window, cx, None)
        })
        .expect("list");
    match step {
        SurfaceCommit::Ready(result) => match *result {
            OpResult::Surfaces(items) => items,
            other => panic!("{other:?}"),
        },
        SurfaceCommit::Paint => panic!("list does not wait for a frame"),
    }
}

pub(in crate::tests) fn emit_open(
    cx: &mut gpui::App,
    plugin: &str,
    panel: &str,
    mark: &str,
) -> async_channel::Receiver<Result<(), String>> {
    let ui = kg_plugins::HostUi::global(cx).expect("host");
    let (reply, incoming) = async_channel::bounded(1);
    ui.update(cx, |_, cx| {
        cx.emit(kg_plugins::HostUiEvent::OpenPanel {
            plugin: PluginId(plugin.into()),
            panel: panel.into(),
            props: json!({ "mark": mark }),
            reply,
        });
    });
    incoming
}

pub(in crate::tests) fn assert_replaced(reply: &async_channel::Receiver<Result<(), String>>) {
    let err = replied(reply).unwrap_err();
    assert!(err.contains("replaced"), "{err}");
}

pub(in crate::tests) fn tap_then_settings(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    kagan: &gpui::Entity<crate::kagan::Kagan>,
) {
    cx.update_window(window, |_, window, cx| {
        let keystroke = kg_core::parse_key("escape").unwrap();
        window.dispatch_event(
            gpui::KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held: false,
                prefer_character_input: false,
            }
            .to_platform_input(),
            cx,
        );
        window.dispatch_event(gpui::KeyUpEvent { keystroke }.to_platform_input(), cx);
        kagan.update(cx, |kagan, cx| kagan.open_settings(window, cx));
    })
    .unwrap();
}

#[gpui::test]
fn a_pending_surface_yields_to_archived(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open_with_plugins_then(cx, install_pair);
    let thread = run_shell(cx);
    click(cx, window, &format!("thread-{thread}"));
    cx.dispatch_action(window, crate::kagan::ArchiveThread);
    wait_until(cx, |cx| thread_record(cx, &thread).archived_at.is_some());
    let _asked =
        cx.update(|cx| Workspace::ask_for_person(None, None, "Waiting?".into(), vec![], cx));
    cx.run_until_parked();
    wide(cx, window);
    // The question drew the panels over the center; Escape gives the rail back before the click.
    press_key(cx, window, "escape");
    assert!(!shows(cx, window, "right-overlay-panel"));
    open_surface(cx, ALPHA, "page").unwrap();
    wait_until(cx, |cx| shows(cx, window, "surface-page"));
    wait_until(cx, |cx| web_panel_shown(cx, window, ALPHA, "page"));
    let left = saved(cx, "main.left-sidebar");
    let right = kagan.read_with(cx, |kagan, _| kagan.right_open());

    let reply = cx
        .update_window(window, |_, window, cx| {
            let incoming = emit_open(cx, ALPHA, "tool", "lost");
            window.defer(cx, |window, cx| {
                let _ = crate::ui_dispatch::click(
                    window,
                    &gpui::ElementId::Name("sidebar-new-thread".into()),
                    cx,
                );
            });
            incoming
        })
        .unwrap();
    cx.run_until_parked();
    assert_replaced(&reply);
    click(cx, window, "archived");
    wait_until(cx, |cx| shows(cx, window, "archived-search"));
    assert!(shows(cx, window, "archived-search"));
    assert_eq!(focused_of(cx, window, "archived-search"), Some(true));
    assert_eq!(
        label(cx, window, "archived-note"),
        "Restoring brings the thread back. The program stays stopped."
    );
    assert!(!shows(cx, window, "surface-page"));
    assert!(!shows(cx, window, &body(ALPHA, "side")));
    assert!(!shows(cx, window, &web_panel_id(ALPHA, "side")));
    assert!(!shows(cx, window, &web_panel_id(ALPHA, "page")));
    assert_eq!(saved(cx, "main.left-sidebar"), left);
    assert_eq!(kagan.read_with(cx, |kagan, _| kagan.right_open()), right);
}

#[gpui::test]
fn a_pending_open_yields_to_a_thread(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open_with_plugins_then(cx, install_pair);
    wide(cx, window);
    let first = run_shell(cx);
    let second = run_shell(cx);
    click(cx, window, &format!("thread-{}", first.0));
    let reply = cx
        .update_window(window, |_, window, cx| {
            let incoming = emit_open(cx, ALPHA, "page", "lost");
            let pending = read_list(&kagan, window, cx);
            assert!(!item(&pending, ALPHA, "page").open, "{pending:?}");
            assert!(!item(&pending, ALPHA, "page").visible, "{pending:?}");
            let (thread_reply, _thread_in) = async_channel::bounded(1);
            let ui = kg_plugins::HostUi::global(cx).expect("host");
            ui.update(cx, |_, cx| {
                cx.emit(kg_plugins::HostUiEvent::OpenThread {
                    id: second.clone(),
                    reply: thread_reply,
                });
            });
            incoming
        })
        .unwrap();
    cx.run_until_parked();
    assert_replaced(&reply);
    assert!(!shows(cx, window, "surface-page"));
    assert!(!item(&surfaces(cx), ALPHA, "page").open);
    assert_eq!(
        cx.update(|cx| kagan.read(cx).shown_thread(cx)),
        Some(second)
    );
}

#[gpui::test]
fn a_pending_open_yields_to_settings(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open_with_plugins_then(cx, install_pair);
    wide(cx, window);
    show_thread(cx, window);
    let reply = cx
        .update_window(window, |_, window, cx| {
            let incoming = emit_open(cx, ALPHA, "page", "lost");
            let kagan = kagan.clone();
            window.defer(cx, move |window, cx| {
                kagan.update(cx, |kagan, cx| kagan.open_settings(window, cx));
            });
            incoming
        })
        .unwrap();
    cx.run_until_parked();
    assert_replaced(&reply);
    assert!(shows(cx, window, "settings-page"));
    assert!(!terminal_focused(cx, window, &kagan));
    assert!(!shows(cx, window, "surface-page"));
}

#[gpui::test]
fn a_pending_close_yields_to_settings(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open_with_plugins_then(cx, install_pair);
    wide(cx, window);
    show_thread(cx, window);
    open_surface(cx, ALPHA, "page").unwrap();
    wait_until(cx, |cx| shows(cx, window, "surface-page"));
    wait_until(cx, |cx| web_panel_shown(cx, window, ALPHA, "page"));
    tap_then_settings(cx, window, &kagan);
    cx.run_until_parked();
    assert!(shows(cx, window, "settings-page"));
    assert!(!terminal_focused(cx, window, &kagan));
    assert!(!shows(cx, window, "surface-page"));
    assert!(!shows(cx, window, &web_panel_id(ALPHA, "page")));
}

#[gpui::test]
fn a_pending_open_yields_to_a_plugin_change(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_pair);
    wide(cx, window);
    let reply = cx
        .update_window(window, |_, window, cx| {
            let incoming = emit_open(cx, ALPHA, "page", "lost");
            let id = PluginId(ALPHA.into());
            window.defer(cx, move |_, cx| {
                kg_plugins::PluginHost::global(cx)
                    .update(cx, |host, cx| host.disable_loaded(&id, cx));
            });
            incoming
        })
        .unwrap();
    cx.run_until_parked();
    assert_replaced(&reply);
    assert!(!shows(cx, window, "surface-page"));
    assert!(surfaces(cx).iter().all(|item| item.plugin.0 != ALPHA));
}

#[gpui::test]
fn list_hides_a_waiting_surface_and_a_zero_height_body(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open_with_plugins_then(cx, install_blank);
    wide(cx, window);
    cx.run_until_parked();
    assert_eq!(
        item(&surfaces(cx), BLANK, "side").placement,
        SurfacePlacement::Right
    );
    assert!(!item(&surfaces(cx), BLANK, "side").open);

    cx.simulate_window_resize(window, gpui::size(gpui::px(800.), gpui::px(40.)));
    cx.run_until_parked();
    let reply = cx
        .update_window(window, |_, window, cx| {
            let incoming = emit_open(cx, BLANK, "page", "gone");
            let pending = read_list(&kagan, window, cx);
            assert!(!item(&pending, BLANK, "page").open, "{pending:?}");
            assert!(!item(&pending, BLANK, "page").visible, "{pending:?}");
            incoming
        })
        .unwrap();
    cx.run_until_parked();
    let err = replied(&reply).unwrap_err();
    assert!(err.contains("not on screen"), "{err}");
    assert!(!item(&surfaces(cx), BLANK, "page").open);
    assert!(!item(&surfaces(cx), BLANK, "page").visible);
}
