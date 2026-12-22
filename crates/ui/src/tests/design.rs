use gpui::{AnyWindowHandle, AppContext as _, Bounds, ElementId, Pixels, TestAppContext, px, size};
use kg_core::Workspace;
use kg_domain::{Op, OpResult, UiOp};
use kg_kit::component::ActiveTheme as _;

use crate::tests::kagan::{
    focused_name, focused_of, hint_of, label, open, open_empty, run_shell, shows, value_of,
    wait_until,
};
use crate::ui_registry;

fn bounds(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) -> Option<Bounds<Pixels>> {
    cx.update_window(window, |_, window, _| ui_registry::bounds(window, id))
        .unwrap()
}

fn drawn(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) -> bool {
    bounds(cx, window, id).is_some()
}

fn disabled_of(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) -> Option<bool> {
    cx.update_window(window, |_, window, _| {
        ui_registry::find(window, &ElementId::Name(id.to_owned().into())).and_then(|e| e.disabled)
    })
    .unwrap()
}

fn focused_count(cx: &mut TestAppContext, window: AnyWindowHandle) -> usize {
    cx.update_window(window, |_, window, _| {
        ui_registry::snapshots(window)
            .into_iter()
            .filter(|element| element.focused == Some(true))
            .count()
    })
    .unwrap()
}

fn draw(cx: &mut TestAppContext, window: AnyWindowHandle) {
    cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))
        .unwrap();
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

#[gpui::test]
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
        "design-space-xxl",
        "design-alpha-faint",
        "design-alpha-banner-edge",
        "design-button-primary-normal",
        "design-button-primary-disabled",
        "design-button-secondary-normal",
        "design-button-quiet-normal",
        "design-button-link-normal",
        "design-button-form",
        "design-button-icon",
        "design-button-selected",
        "design-button-loading",
        "design-button-menu",
        "design-icon-button-quiet",
        "design-icon-button-primary",
        "design-icon-button-secondary",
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
        "design-icon-button-loading",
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
#[gpui::test]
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
#[gpui::test]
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
#[gpui::test]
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

#[gpui::test]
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

#[gpui::test]
fn a_rows_title_keeps_its_width_in_every_gallery_state(cx: &mut TestAppContext) {
    let (window, _data) = open_design(cx);
    let title_state = |cx: &mut TestAppContext, state: &str| {
        let title =
            bounds(cx, window, &format!("design-row-{state}-title")).expect("the row's title");
        (f32::from(title.size.width), title.origin.x)
    };
    let (rest, rest_x) = title_state(cx, "rest");
    // The action keeps its room in every state, so no state moves or re-cuts the title.
    for state in ["hover", "focused", "long", "selected"] {
        let (width, x) = title_state(cx, state);
        assert!(
            (width - rest).abs() < 0.5,
            "the {state} title changed width"
        );
        assert!(
            f32::from(x - rest_x).abs() < 0.5,
            "the {state} title moved from {rest_x} to {x}"
        );
    }
}

#[gpui::test]
fn a_live_rows_title_keeps_its_place_when_the_keyboard_reaches_it(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    let row = format!("thread-{}", id.0);
    let title = format!("{row}-title");
    wait_until(cx, |cx| shows(cx, window, &row));
    assert_eq!(
        focused_of(cx, window, &row),
        Some(false),
        "the row starts at rest"
    );
    let rest = bounds(cx, window, &title).expect("the row's title");
    crate::tests::sidebar::layout::focus_row(cx, window, &row);
    assert_eq!(
        focused_of(cx, window, &row),
        Some(true),
        "the keyboard reached the row"
    );
    let focused = bounds(cx, window, &title).expect("the row's title");
    assert!(
        (f32::from(focused.size.width) - f32::from(rest.size.width)).abs() < 0.5,
        "focusing the row changed the title's width"
    );
    assert!(
        f32::from(focused.origin.x - rest.origin.x).abs() < 0.5,
        "focusing the row moved the title from {} to {}",
        rest.origin.x,
        focused.origin.x
    );
}

#[gpui::test]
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
        "design-button-primary-normal",
        "design-button-secondary-normal",
        "design-button-quiet-normal",
        "design-button-link-normal",
        "design-button-form",
        "design-icon-button-quiet",
        "design-icon-button-primary",
        "design-icon-button-secondary",
    ] {
        assert!(seen.contains(id), "Tab never reached {id}");
    }
}

#[gpui::test]
fn every_tab_from_open_wraps_to_close_in_the_buttons_order(cx: &mut TestAppContext) {
    let (window, _data) = open_design(cx);
    let mut seen = Vec::new();
    for _ in 0..32 {
        cx.simulate_keystrokes(window, "tab");
        cx.run_until_parked();
        let focused = focused_name(cx, window).expect("Tab left the gallery with nothing focused");
        if focused == "design-close" {
            assert_eq!(seen, READY, "the buttons' Tab order changed");
            return;
        }
        seen.push(focused);
    }
    panic!("Tab never wrapped back to Close");
}

#[gpui::test]
fn wrapping_to_close_does_not_scroll_the_body(cx: &mut TestAppContext) {
    let (window, _data) = open_design(cx);
    let last = READY[READY.len() - 1];
    for _ in 0..32 {
        if focused_name(cx, window).as_deref() == Some(last) {
            break;
        }
        cx.simulate_keystrokes(window, "tab");
        cx.run_until_parked();
    }
    assert_eq!(focused_name(cx, window).as_deref(), Some(last));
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

#[gpui::test]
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
    for _ in 0..32 {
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

#[gpui::test]
fn scrolling_the_gallery_fades_the_cut_edge(cx: &mut TestAppContext) {
    let (window, _data) = open_design(cx);
    assert!(!drawn(cx, window, "design-scroll-top-fade"));
    let scroll = bounds(cx, window, "design-scroll").expect("the scroll column has bounds");
    crate::tests::settings::page::wheel(cx, window, scroll.center(), -300.);
    assert!(drawn(cx, window, "design-scroll-top-fade"));
}

#[gpui::test]
fn escape_closes_the_gallery(cx: &mut TestAppContext) {
    let (window, _data) = open_design(cx);
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    assert!(
        !shows(cx, window, "design-page"),
        "Escape left the page open"
    );
}

#[gpui::test]
fn the_header_close_activates_from_the_keyboard(cx: &mut TestAppContext) {
    let (window, _data) = open_design(cx);
    assert_eq!(focused_name(cx, window).as_deref(), Some("design-close"));
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    assert!(!shows(cx, window, "design-page"), "Enter did not close");
}

const READY: [&str; 9] = [
    "design-button-primary-normal",
    "design-button-secondary-normal",
    "design-button-quiet-normal",
    "design-button-link-normal",
    "design-button-form",
    "design-button-menu",
    "design-icon-button-quiet",
    "design-icon-button-primary",
    "design-icon-button-secondary",
];

#[gpui::test]
fn a_button_is_24_high_and_a_form_button_is_32(cx: &mut TestAppContext) {
    let (window, _data) = open_design(cx);
    for id in READY {
        let height = bounds(cx, window, id)
            .unwrap_or_else(|| panic!("{id} did not draw"))
            .size
            .height;
        let want = if id == "design-button-form" { 32. } else { 24. };
        assert_eq!(height, px(want), "{id} is not {want} high");
    }
    assert_eq!(label(cx, window, "design-button-primary-normal"), "Button");
}

#[gpui::test]
fn a_buttons_label_is_the_body_size(cx: &mut TestAppContext) {
    let (window, _data) = open_design(cx);
    let drawn = bounds(cx, window, "design-button-primary-normal-label")
        .expect("the button's label did not draw")
        .size
        .width
        .as_f32();
    let body = cx
        .update_window(window, |_, window, cx| {
            let family = cx.theme().font_family.clone();
            crate::design::text_width(
                "Button",
                &family,
                crate::theme::type_body(cx),
                gpui::FontWeight::NORMAL,
                window,
            )
        })
        .unwrap();
    assert!(
        (drawn - body).abs() < 0.5,
        "the label drew {drawn} wide, the body size is {body}"
    );
}

#[gpui::test]
fn a_button_without_a_handle_keeps_one_focus_owner(cx: &mut TestAppContext) {
    const ID: &str = "design-button-fallback";
    let (window, _data) = open_design(cx);
    let focus = cx
        .update_window(window, |_, window, _| {
            ui_registry::find(window, &ElementId::Name(ID.to_owned().into()))
                .and_then(|element| element.focus)
        })
        .unwrap()
        .expect("the button with no handle tracks no focus handle");
    cx.update_window(window, |_, window, cx| window.focus(&focus, cx))
        .unwrap();
    cx.run_until_parked();
    assert_eq!(focused_name(cx, window).as_deref(), Some(ID));
    draw(cx, window);
    draw(cx, window);
    assert_eq!(
        focused_name(cx, window).as_deref(),
        Some(ID),
        "focus left the button over two frames"
    );
}

#[gpui::test]
fn every_button_is_one_tab_stop_with_one_focus_owner(cx: &mut TestAppContext) {
    let (window, _data) = open_design(cx);
    for id in READY {
        for _ in 0..32 {
            if focused_name(cx, window).as_deref() == Some(id) {
                break;
            }
            cx.simulate_keystrokes(window, "tab");
            cx.run_until_parked();
        }
        assert_eq!(
            focused_name(cx, window).as_deref(),
            Some(id),
            "Tab never reached {id}"
        );
        assert_eq!(
            focused_count(cx, window),
            1,
            "{id} is reported by more than one node"
        );
        draw(cx, window);
        draw(cx, window);
        assert_eq!(
            focused_of(cx, window, id),
            Some(true),
            "{id} lost the keyboard on the next frame"
        );
        assert_eq!(focused_count(cx, window), 1, "{id} has two focus owners");
    }
}

#[gpui::test]
fn a_disabled_button_says_why(cx: &mut TestAppContext) {
    let (window, _data) = open_design(cx);
    for id in [
        "design-button-primary-disabled",
        "design-button-secondary-disabled",
        "design-button-quiet-disabled",
        "design-button-link-disabled",
        "design-button-form-disabled",
        "design-icon-button-quiet-disabled",
        "design-icon-button-primary-disabled",
        "design-icon-button-secondary-disabled",
    ] {
        assert_eq!(
            disabled_of(cx, window, id),
            Some(true),
            "{id} reads as live"
        );
        assert_eq!(
            hint_of(cx, window, id).as_deref(),
            Some("Unavailable until a thread is chosen."),
            "{id} does not say why it is off"
        );
    }
}
