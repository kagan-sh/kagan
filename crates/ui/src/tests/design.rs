use gpui_kit::{AnyWindowHandle, AppContext as _, Bounds, ElementId, Pixels, TestAppContext};
use kg_core::Workspace;
use kg_domain::{Op, OpResult, UiOp};

use crate::tests::kagan::{focused_name, label, open_empty, shows};
use crate::ui_registry;

fn element_bounds(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    id: &str,
) -> Option<Bounds<Pixels>> {
    cx.update_window(window, |_, window, _| {
        ui_registry::snapshots(window)
            .into_iter()
            .find(|element| element.path.last() == Some(&ElementId::Name(id.to_owned().into())))
            .map(|element| element.bounds)
    })
    .unwrap()
}

fn focused_bounds(cx: &mut TestAppContext, window: AnyWindowHandle) -> Option<Bounds<Pixels>> {
    cx.update_window(window, |_, window, _| {
        ui_registry::snapshots(window)
            .into_iter()
            .find(|element| element.focused == Some(true))
            .map(|element| element.bounds)
    })
    .unwrap()
}

fn drawn(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) -> bool {
    cx.update_window(window, |_, window, _| {
        ui_registry::find(window, &ElementId::Name(id.to_owned().into())).is_some()
    })
    .unwrap()
}

fn outside_the_page(focused: &Bounds<Pixels>, page: &Bounds<Pixels>) -> bool {
    focused.top() < page.top()
        || focused.bottom() > page.bottom()
        || focused.left() < page.left()
        || focused.right() > page.right()
}

fn open_design(cx: &mut TestAppContext) -> (AnyWindowHandle, tempfile::TempDir) {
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
        "design-button-primary-normal",
        "design-button-primary-disabled",
        "design-fixed-form-control-height",
        "design-focus-width",
        "design-disabled-ink",
        "design-scrim",
    ] {
        assert!(drawn(cx, window, id), "{id} did not draw");
    }
    // Every swatch is named the token's spelling in a theme file, not the Rust field's.
    for name in [
        "bg",
        "surface",
        "raised",
        "hover",
        "ink",
        "muted",
        "line",
        "accent",
        "action",
        "primaryForeground",
        "working",
        "needs",
        "failed",
        "idle",
        "added",
    ] {
        let id = format!("design-palette-{name}");
        assert!(drawn(cx, window, &id), "{id} did not draw");
        assert_eq!(
            label(cx, window, &id),
            format!("Palette {name}"),
            "{id} is not labelled with the theme file's name"
        );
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
        let page = element_bounds(cx, window, "design-page").expect("the page has bounds");
        let field = focused_bounds(cx, window).expect("the focused control has bounds");
        assert!(
            !outside_the_page(&field, &page),
            "Tab left {focused} outside design-page: {field:?} not in {page:?}"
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
fn nine_tabs_from_open_wrap_to_close(cx: &mut TestAppContext) {
    let (window, _data) = open_design(cx);
    for _ in 0..9 {
        cx.simulate_keystrokes(window, "tab");
        cx.run_until_parked();
    }
    assert_eq!(
        focused_name(cx, window).as_deref(),
        Some("design-close"),
        "nine Tabs did not wrap back to Close"
    );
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
