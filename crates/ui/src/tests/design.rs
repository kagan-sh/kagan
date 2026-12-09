use gpui_kit::{AnyWindowHandle, AppContext as _, Bounds, Pixels, TestAppContext, px, size};
use kg_core::Workspace;
use kg_domain::{Op, OpResult, UiOp};

use crate::tests::kagan::{focused_name, label, open_empty, shows, value_of};
use crate::ui_registry;

fn bounds(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) -> Option<Bounds<Pixels>> {
    cx.update_window(window, |_, window, _| ui_registry::bounds(window, id))
        .unwrap()
}

fn drawn(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) -> bool {
    bounds(cx, window, id).is_some()
}

fn inside(field: &Bounds<Pixels>, viewport: &Bounds<Pixels>) -> bool {
    field.top() >= viewport.top()
        && field.bottom() <= viewport.bottom()
        && field.left() >= viewport.left()
        && field.right() <= viewport.right()
}

fn open_design(cx: &mut TestAppContext) -> (AnyWindowHandle, tempfile::TempDir) {
    let (_kagan, window, data) = open_empty(cx);
    let opened = cx.update(|cx| Workspace::dispatch(Op::Ui(UiOp::Design), cx));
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
        "design-sample-title",
        "design-empty",
        "design-overlay-card",
        "design-popover-card",
        "activity-log",
        "activity-row-0",
        "activity-row-0-event",
        "design-row-rest",
        "design-row-hover",
        "design-row-selected",
        "design-row-focused",
        "design-row-long",
        "design-icon-button-normal",
        "design-icon-button-selected",
        "design-mark-needs",
        "design-mark-ended",
        "design-meridian",
        "design-meridian-bar",
        "design-meridian-ledger",
        "design-diamond-yours",
        "design-diamond-agent",
        "design-keycap-single",
        "design-keycap-chord",
        "design-keycap-unset",
        "design-keycap-waiting",
        "design-keycap-focused",
        "design-choice-row",
        "design-choice-rest",
        "design-choice-tile",
        "design-choice-segment",
        "design-field",
        "design-field-error",
        "design-search",
        "design-inline-form",
        "design-note-hint",
        "design-note-needs",
        "design-note-failed",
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

// The gallery's ended sample is the terminal's, so its tooltip and name never call it Claude Code.
#[gpui_kit::test]
fn the_gallery_ended_sample_is_the_terminals(cx: &mut TestAppContext) {
    let (window, _data) = open_design(cx);
    assert_eq!(label(cx, window, "design-mark-ended"), "Terminal");
    assert_eq!(
        value_of(cx, window, "design-mark-ended"),
        Some("ended".into())
    );
}

// The gallery names each note's tone, so the three the composer draws are on the page a reviewer
// checks the colours on.
#[gpui_kit::test]
fn the_gallery_names_the_three_note_tones(cx: &mut TestAppContext) {
    let (window, _data) = open_design(cx);
    for (id, tone) in [
        ("design-note-hint", "Hint"),
        ("design-note-needs", "Needs"),
        ("design-note-failed", "Failed"),
    ] {
        assert_eq!(label(cx, window, id), tone, "{id} does not say its tone");
    }
}

// A keycap is 24 points high and at least 28 wide; the keys of one chord sit 4 points apart.
#[gpui_kit::test]
fn a_keycap_is_24_high_and_a_chord_is_two_caps_4_apart(cx: &mut TestAppContext) {
    let (window, _data) = open_design(cx);
    for id in [
        "design-keycap-single-key",
        "design-keycap-chord-0",
        "design-keycap-chord-1",
        "design-keycap-unset-key",
        "design-keycap-waiting-0",
        "design-keycap-waiting-1",
    ] {
        let cap = bounds(cx, window, id).unwrap_or_else(|| panic!("{id} did not draw"));
        assert_eq!(cap.size.height, px(24.), "{id} is not 24 high");
        assert!(cap.size.width >= px(28.), "{id} is under 28 wide");
    }
    let first = bounds(cx, window, "design-keycap-chord-0").expect("the first cap");
    let second = bounds(cx, window, "design-keycap-chord-1").expect("the second cap");
    assert_eq!(
        f32::from(second.origin.x - (first.origin.x + first.size.width)),
        4.,
        "the second cap is not 4 points after the first"
    );
}

#[gpui_kit::test]
fn the_gallery_draws_the_overlay_and_popover_at_their_own_widths(cx: &mut TestAppContext) {
    let (window, _data) = open_design(cx);
    assert_eq!(
        bounds(cx, window, "design-overlay")
            .expect("the overlay drew")
            .size
            .width,
        px(560.),
        "the overlay card is 560 wide"
    );
    assert_eq!(
        bounds(cx, window, "design-popover")
            .expect("the popover drew")
            .size
            .width,
        px(320.),
        "the small popover card is 320 wide"
    );
}

#[gpui_kit::test]
fn a_rows_title_keeps_its_width_in_every_gallery_state(cx: &mut TestAppContext) {
    let (window, _data) = open_design(cx);
    let mut width = |state: &str| {
        let title =
            bounds(cx, window, &format!("design-row-{state}-title")).expect("the row's title");
        f32::from(title.size.width)
    };
    let rest = width("rest");
    for state in ["hover", "focused", "long"] {
        assert!(
            (width(state) - rest).abs() < 0.5,
            "the {state} title changed width"
        );
    }
    // The chosen row keeps its action in view, so its title gives up exactly that room.
    assert!(
        width("selected") < rest,
        "the chosen title runs under its action"
    );
    let row = bounds(cx, window, "design-row-rest").expect("the rest row");
    let title = bounds(cx, window, "design-row-rest-title").expect("the rest row's title");
    let title_right = f32::from(title.origin.x + title.size.width);
    let content_right = f32::from(row.origin.x + row.size.width) - 8.;
    assert!(
        (title_right - content_right).abs() < 0.5,
        "the title ends at {title_right}, not the row's content edge {content_right}"
    );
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
        let field = bounds(cx, window, &focused).expect("the focused control has bounds");
        // The body stops live in the scroll column; Close is in the header and does not.
        let viewport = if focused == "design-close" {
            bounds(cx, window, "design-page")
        } else {
            bounds(cx, window, "design-scroll")
        }
        .expect("the page has a viewport");
        assert!(
            inside(&field, &viewport),
            "{focused} is not inside its viewport: {field:?} not in {viewport:?}"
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
fn wrapping_to_close_does_not_scroll_the_body(cx: &mut TestAppContext) {
    let (window, _data) = open_design(cx);
    for _ in 0..8 {
        cx.simulate_keystrokes(window, "tab");
        cx.run_until_parked();
    }
    let before = bounds(cx, window, "design-space-md").expect("the body has bounds");
    cx.simulate_keystrokes(window, "tab");
    cx.run_until_parked();
    assert_eq!(focused_name(cx, window).as_deref(), Some("design-close"));
    let after = bounds(cx, window, "design-space-md").expect("the body still has bounds");
    assert_eq!(
        before, after,
        "the wrap to Close scrolled the body it does not own"
    );
}

#[gpui_kit::test]
fn a_narrow_window_keeps_every_stop_in_its_viewport(cx: &mut TestAppContext) {
    let (window, _data) = open_design(cx);
    cx.simulate_window_resize(window, size(px(528.), px(720.)));
    cx.run_until_parked();
    let page = bounds(cx, window, "design-page").expect("the page has bounds");
    assert!(
        page.size.width > px(300.),
        "the narrow page collapsed to {:?}",
        page.size.width
    );
    for _ in 0..9 {
        cx.simulate_keystrokes(window, "tab");
        cx.run_until_parked();
        let focused = focused_name(cx, window).expect("Tab left the gallery with nothing focused");
        let field = bounds(cx, window, &focused).expect("the focused control has bounds");
        let viewport = if focused == "design-close" {
            page
        } else {
            bounds(cx, window, "design-scroll").expect("the scroll column has bounds")
        };
        assert!(
            inside(&field, &viewport),
            "{focused} is not inside its viewport at 528x720: {field:?} not in {viewport:?}"
        );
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

#[gpui_kit::test]
fn the_header_close_activates_from_the_keyboard(cx: &mut TestAppContext) {
    let (window, _data) = open_design(cx);
    assert_eq!(focused_name(cx, window).as_deref(), Some("design-close"));
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    assert!(!shows(cx, window, "design-page"), "Enter did not close");
}
