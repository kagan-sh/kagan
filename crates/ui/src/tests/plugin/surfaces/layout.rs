use crate::kagan::screen_read;
use crate::kagan::web_panel::frame;

use gpui::{AnyWindowHandle, AppContext as _, TestAppContext, px, size};
use kg_core::Workspace;
use kg_domain::{Op, OpResult, PluginId, PreferenceOp};
use serde_json::json;

use super::{
    ALPHA, BLANK, body, close_surface, install_blank, install_pair, item, open_surface, run,
    surfaces, tab_to, web_panel_id, web_panel_shown, wide, width_of,
};
use crate::tests::kagan::{
    click, focused_of, open_preview_with_plugins_then, open_with_plugins_then, press_key,
    run_shell, selected_of, shows, wait_until,
};

pub(in crate::tests) fn saved(cx: &mut TestAppContext, key: &str) -> serde_json::Value {
    let get = cx.update(|cx| {
        Workspace::dispatch(Op::Preference(PreferenceOp::Get { key: key.into() }), cx)
    });
    match cx.foreground_executor().block_test(get).unwrap() {
        OpResult::Setting(value) => value,
        other => panic!("{other:?}"),
    }
}

pub(in crate::tests) fn terminal_focused(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    kagan: &gpui::Entity<crate::kagan::Kagan>,
) -> bool {
    cx.update_window(window, |_, window, cx| {
        screen_read::terminal_view(kagan.read(cx)).is_some_and(|view| view.read(cx).focused(window))
    })
    .unwrap()
}

pub(in crate::tests) fn host_opens(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    opens: Vec<(&str, &str, serde_json::Value)>,
) -> Vec<async_channel::Receiver<Result<(), String>>> {
    cx.update_window(window, |_, _, cx| {
        let ui = kg_plugins::HostUi::global(cx).expect("host");
        let mut replies = Vec::new();
        for (plugin, panel, props) in opens {
            let (reply, incoming) = async_channel::bounded(1);
            ui.update(cx, |_, cx| {
                cx.emit(kg_plugins::HostUiEvent::OpenPanel {
                    plugin: PluginId(plugin.into()),
                    panel: panel.into(),
                    props,
                    reply,
                });
            });
            replies.push(incoming);
        }
        replies
    })
    .unwrap()
}

pub(in crate::tests) fn replied(
    receiver: &async_channel::Receiver<Result<(), String>>,
) -> Result<(), String> {
    receiver
        .try_recv()
        .unwrap_or_else(|error| panic!("no reply: {error}"))
}

pub(in crate::tests) fn show_thread(cx: &mut TestAppContext, window: AnyWindowHandle) {
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
}

pub(in crate::tests) fn focus_page_input(cx: &mut TestAppContext, window: AnyWindowHandle) {
    open_surface(cx, ALPHA, "page").unwrap();
    wait_until(cx, |cx| web_panel_shown(cx, window, ALPHA, "page"));
    assert_eq!(focused_of(cx, window, "surface-close"), Some(true));
    click(cx, window, &body(ALPHA, "page"));
    assert_eq!(focused_of(cx, window, &body(ALPHA, "page")), Some(true));
}

#[gpui::test]
fn full_screen_gives_the_right_sidebar_the_window_and_gives_it_back(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_pair);
    wide(cx, window);
    open_surface(cx, ALPHA, "side").unwrap();
    wait_until(cx, |cx| web_panel_shown(cx, window, ALPHA, "side"));
    let right = width_of(cx, window, "right-sidebar");

    click(cx, window, "right-full");
    assert!(!shows(cx, window, "center"));
    assert!(width_of(cx, window, "right-sidebar") > right);
    assert_eq!(selected_of(cx, window, "right-full"), Some(true));

    click(cx, window, "right-full");
    assert!(shows(cx, window, "center"));
    assert!((width_of(cx, window, "right-sidebar") - right).abs() < 0.5);

    click(cx, window, "right-full");
    open_surface(cx, ALPHA, "page").unwrap();
    wait_until(cx, |cx| shows(cx, window, "surface-page"));
    assert_eq!(selected_of(cx, window, "right-full"), Some(false));
}

#[gpui::test]
fn a_failed_open_keeps_the_saved_layout(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open_with_plugins_then(cx, install_blank);
    wide(cx, window);
    click(cx, window, "left-sidebar-toggle");
    assert!(!shows(cx, window, "project-prj_kagan"));
    assert_eq!(saved(cx, "main.left-sidebar"), json!(false));
    let right = kagan.read_with(cx, |kagan, _| kagan.right_open());

    cx.simulate_window_resize(window, size(px(800.), px(40.)));
    cx.run_until_parked();
    let missed = open_surface(cx, BLANK, "page").unwrap_err();
    assert!(missed.to_string().contains("not on screen"), "{missed}");
    wide(cx, window);
    assert_eq!(saved(cx, "main.left-sidebar"), json!(false));
    assert_eq!(kagan.read_with(cx, |kagan, _| kagan.right_open()), right);
    assert!(!shows(cx, window, "project-prj_kagan"));
    assert!(!item(&surfaces(cx), BLANK, "page").open);

    open_surface(cx, BLANK, "side").unwrap();
    wait_until(cx, |cx| item(&surfaces(cx), BLANK, "side").open);
    wait_until(cx, |cx| web_panel_shown(cx, window, BLANK, "side"));
    assert!(item(&surfaces(cx), BLANK, "side").visible);
    assert_eq!(saved(cx, "main.left-sidebar"), json!(false));
}

#[gpui::test]
fn opening_the_same_surface_again_keeps_its_view(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_preview_with_plugins_then(cx, install_pair);
    wide(cx, window);
    open_surface(cx, ALPHA, "tool").unwrap();
    wait_until(cx, |cx| web_panel_shown(cx, window, ALPHA, "tool"));
    let plugin = PluginId(ALPHA.into());
    let slot = format!("panel-{ALPHA}-tool");
    let page = crate::kagan::web_panel::fake_page(ALPHA, "tool");
    page.controls(vec![crate::kagan::web_panel::FakeControl::new(
        "button",
        "Alpha tool",
    )]);
    cx.update(|cx| crate::kagan::testing_page(&plugin, "tool", "ui/tool.html", &slot, true, cx));
    cx.update_window(window, |_, window, cx| {
        crate::ui_dispatch::render_frame(window, cx);
    })
    .unwrap();
    assert_eq!(
        cx.update(|cx| crate::kagan::web_panel::testing_pages(cx).len()),
        1
    );

    open_surface(cx, ALPHA, "tool").unwrap();
    assert_eq!(
        cx.update(|cx| crate::kagan::web_panel::testing_pages(cx).len()),
        1
    );
    assert_eq!(
        cx.update(|cx| crate::kagan::web_panel::testing_pages(cx)[0].file.clone()),
        "ui/tool.html"
    );
    let node = frame::node_id(&slot);
    assert_eq!(
        run(
            cx,
            Op::Ui(kg_domain::UiOp::Click {
                element_id: format!("{node}/1"),
                within: None,
                window: 0,
            })
        ),
        Ok(OpResult::Done)
    );
    assert_eq!(page.clicked(), vec![1]);
}

#[gpui::test]
fn enter_and_space_open_a_plugin_row(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_pair);
    wide(cx, window);
    tab_to(cx, window, "plugins-door");
    press_key(cx, window, "enter");
    wait_until(cx, |cx| shows(cx, window, "plugins-shelf"));
    press_key(cx, window, "enter");
    wait_until(cx, |cx| web_panel_shown(cx, window, ALPHA, "tool"));
    close_surface(cx, ALPHA, "tool").unwrap();
    press_key(cx, window, "enter");
    wait_until(cx, |cx| shows(cx, window, "plugins-shelf"));
    press_key(cx, window, "space");
    wait_until(cx, |cx| web_panel_shown(cx, window, ALPHA, "tool"));
    close_surface(cx, ALPHA, "tool").unwrap();
}

#[gpui::test]
fn overlapping_host_opens_keep_the_first_request(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, |data| {
        install_pair(data);
        install_blank(data);
    });
    wide(cx, window);

    let replies = host_opens(
        cx,
        window,
        vec![
            (ALPHA, "tool", json!({"mark": "one"})),
            (ALPHA, "page", json!({"mark": "two"})),
        ],
    );
    cx.run_until_parked();
    let first = replied(&replies[0]);
    assert!(first.is_ok(), "{first:?}");
    let refused = replied(&replies[1]).unwrap_err();
    assert!(refused.contains("already waiting"), "{refused}");
    wait_until(cx, |cx| web_panel_shown(cx, window, ALPHA, "tool"));
    assert!(item(&surfaces(cx), ALPHA, "tool").visible);
    assert!(!item(&surfaces(cx), ALPHA, "page").open);

    cx.simulate_window_resize(window, size(px(800.), px(40.)));
    cx.run_until_parked();
    let replies = host_opens(
        cx,
        window,
        vec![
            (BLANK, "page", json!({"mark": "gone"})),
            (ALPHA, "page", json!({"mark": "nope"})),
        ],
    );
    cx.run_until_parked();
    let missed = replied(&replies[0]).unwrap_err();
    assert!(missed.contains("not on screen"), "{missed}");
    let refused = replied(&replies[1]).unwrap_err();
    assert!(refused.contains("already waiting"), "{refused}");
    wide(cx, window);
    assert!(web_panel_shown(cx, window, ALPHA, "tool"));
    assert!(!item(&surfaces(cx), ALPHA, "page").open);
    assert!(!shows(cx, window, &body(BLANK, "page")));
    assert!(!shows(cx, window, &web_panel_id(BLANK, "page")));
}
