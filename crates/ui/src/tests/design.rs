use gpui_kit::{AppContext as _, ElementId, TestAppContext};
use kg_core::Workspace;
use kg_domain::{Op, OpResult, UiOp};

use crate::tests::kagan::{focused_name, open_empty, shows};
use crate::ui_registry;

fn drawn(cx: &mut TestAppContext, window: gpui_kit::AnyWindowHandle, id: &str) -> bool {
    cx.update_window(window, |_, window, _| {
        ui_registry::find(window, &ElementId::Name(id.to_owned().into())).is_some()
    })
    .unwrap()
}

fn open_design(cx: &mut TestAppContext) -> (gpui_kit::AnyWindowHandle, tempfile::TempDir) {
    let (_kagan, window, data) = open_empty(cx);
    let opened = cx.update(|cx| Workspace::dispatch(Op::Ui(UiOp::Design { window: 0 }), cx));
    assert_eq!(
        cx.foreground_executor().block_test(opened).unwrap(),
        OpResult::Done
    );
    cx.run_until_parked();
    (window, data)
}

#[gpui_kit::test]
fn design_draws_every_section_and_opens_on_close(cx: &mut TestAppContext) {
    let (window, _data) = open_design(cx);
    assert!(shows(cx, window, "design-page"), "the page did not draw");
    assert_eq!(
        focused_name(cx, window).as_deref(),
        Some("design-close"),
        "Close did not take the keyboard"
    );
    for id in [
        "design-type-body",
        "design-space-md",
        "design-palette-bg",
        "design-palette-added",
        "design-button-primary-normal",
        "design-button-primary-disabled",
        "design-fixed-form-control-height",
        "design-focus-width",
        "design-disabled-ink",
        "design-scrim",
    ] {
        assert!(drawn(cx, window, id), "{id} did not draw");
    }
}

#[gpui_kit::test]
fn tab_walks_the_gallery_and_wraps_there(cx: &mut TestAppContext) {
    let (window, _data) = open_design(cx);
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..32 {
        cx.simulate_keystrokes(window, "tab");
        cx.run_until_parked();
        let focused = focused_name(cx, window).expect("Tab left the gallery with nothing focused");
        assert!(
            focused.starts_with("design-"),
            "Tab reached {focused}, outside the gallery"
        );
        seen.insert(focused);
    }
    for id in [
        "design-close",
        "design-button-default-normal",
        "design-button-primary-normal",
        "design-button-outline-normal",
        "design-button-ghost-normal",
        "design-button-danger-normal",
        "design-button-success-normal",
        "design-button-link-normal",
        "design-button-text-normal",
    ] {
        assert!(seen.contains(id), "Tab never reached {id}");
    }
}

#[gpui_kit::test]
fn escape_closes_the_gallery(cx: &mut TestAppContext) {
    let (window, _data) = open_design(cx);
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    assert!(
        !shows(cx, window, "design-page"),
        "Escape left the page open"
    );
}
