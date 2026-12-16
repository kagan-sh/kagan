use gpui_kit::{AnyWindowHandle, AppContext as _, ElementId, TestAppContext, px, size};
use kg_core::Workspace;
use kg_domain::{Op, OpError, OpResult, PluginId, PluginOp};

use kg_plugins::PluginHost;

use super::{PAGE, PAGE_FRAME, open_with_plugins, shows, wait_until};

#[gpui_kit::test]
fn reloading_a_plugin_mounts_its_panel_again(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins(cx, true);
    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    cx.run_until_parked();
    let id = PluginId(PAGE.into());
    let opened = cx.update(|cx| {
        Workspace::dispatch(
            Op::Surface(kg_domain::SurfaceOp::Open {
                plugin: id.clone(),
                id: "page".into(),
            }),
            cx,
        )
    });
    cx.foreground_executor().block_test(opened).unwrap();
    wait_until(cx, |cx| shows(cx, window, "panel-dev.test.page-page-body"));
    let before = cx
        .update(|cx| PluginHost::global(cx).read(cx).generation(&id))
        .expect("the page plugin has loaded");

    let reload = cx.update(|cx| {
        Workspace::dispatch(
            Op::Plugin(PluginOp::Reload {
                id: id.clone(),
                thread_id: None,
            }),
            cx,
        )
    });
    cx.foreground_executor().block_test(reload).unwrap();
    cx.run_until_parked();

    let after = cx
        .update(|cx| PluginHost::global(cx).read(cx).generation(&id))
        .expect("the page plugin is still loaded");
    assert!(after > before, "the reload did not load the plugin again");
    wait_until(cx, |cx| shows(cx, window, "panel-dev.test.page-page-body"));
    assert!(!shows(cx, window, PAGE_FRAME));
}

pub(in crate::tests) fn observed_label(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    name: &str,
) -> Option<String> {
    cx.update_window(window, |_, window, _| {
        crate::ui_registry::find(window, &ElementId::Name(name.to_owned().into()))
            .and_then(|element| element.label.as_deref().map(str::to_owned))
    })
    .unwrap()
}

/// A click through the driver, as `kg ui click` sends it.
pub(in crate::tests) fn click_through_driver(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    name: &str,
    within: Option<&str>,
) -> Result<(), OpError> {
    let within = within.map(|within| ElementId::Name(within.to_owned().into()));
    cx.update_window(window, |_, window, cx| {
        crate::ui_dispatch::click_within(
            window,
            &ElementId::Name(name.to_owned().into()),
            within.as_ref(),
            cx,
        )
    })
    .unwrap()
}

pub(in crate::tests) fn run_op(cx: &mut TestAppContext, op: Op) -> OpResult {
    let task = cx.update(|cx| Workspace::dispatch(op, cx));
    cx.foreground_executor().block_test(task).unwrap()
}

pub(in crate::tests) fn open_surface(cx: &mut TestAppContext, plugin: &PluginId, id: &str) {
    let opened = cx.update(|cx| {
        Workspace::dispatch(
            Op::Surface(kg_domain::SurfaceOp::Open {
                plugin: plugin.clone(),
                id: id.into(),
            }),
            cx,
        )
    });
    cx.foreground_executor().block_test(opened).unwrap();
}
