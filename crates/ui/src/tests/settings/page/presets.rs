use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;

use gpui::{AnyWindowHandle, Entity, TestAppContext, px, size};
use kg_core::Workspace;
use serde_json::{Value, json};

use super::{aria_label, pane_width, saved};
use crate::kagan::Kagan;
use crate::tests::kagan::{
    bounds_of, click, open, open_settings, selected_of, shows, value_of, wait_until,
};
use crate::tests::plugin::panels::disabled_of;
use crate::theme::{Density, ThemeState};

fn write_layout_files(data: &Path) {
    let dir = data.join("layouts");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("focus.json"),
        r#"{
            "name": "Focus",
            "sidebar": { "defaultOpen": true, "width": 220, "compactRows": true },
            "drawer": { "defaultOpen": true, "width": 360 },
            "activityStrip": { "visible": false, "pluginStatus": false },
            "density": "compact",
            "slots": { "threads": "dev.example.missing" }
        }"#,
    )
    .unwrap();
    std::fs::write(dir.join("broken.json"), "{ not json").unwrap();
    std::fs::write(dir.join("quiet.json"), "{}").unwrap();
}

fn wait_for_saved(cx: &mut TestAppContext, expected: &[(&str, Value)]) {
    wait_until(cx, |cx| {
        expected.iter().all(|(key, value)| saved(cx, key) == *value)
    });
}

fn preset_label(cx: &mut TestAppContext, window: AnyWindowHandle) -> Option<String> {
    value_of(cx, window, "layout-preset")
}

fn wait_for_density(cx: &mut TestAppContext, density: Density) {
    wait_until(cx, |cx| {
        cx.update(|cx| {
            let state = ThemeState::global(cx);
            state.read(cx).density == density
        })
    });
}

#[gpui::test]
fn choosing_a_layout_preset_applies_widths_visibility_density_and_slots(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    cx.run_until_parked();
    let _asked =
        cx.update(|cx| Workspace::ask_for_person(None, None, "Waiting?".into(), vec![], cx));
    cx.run_until_parked();
    write_layout_files(data.path());
    open_settings(cx, window);
    click(cx, window, "settings-section-appearance");
    assert!(shows(cx, window, "setting-row-layout-preset"));
    assert!(
        aria_label(cx, window, "setting-row-layout-preset-note")
            .unwrap_or_default()
            .contains("broken"),
        "an unreadable preset is named in the row note"
    );
    assert_eq!(preset_label(cx, window).as_deref(), Some("Built-in"));
    click(cx, window, "layout-preset");
    click(cx, window, "layout-preset-focus");
    wait_for_saved(
        cx,
        &[
            ("main.left-width", json!(220.)),
            ("main.right-width", json!(360.)),
            ("main.left-sidebar", json!(true)),
            ("drawer-default-open", json!(true)),
            ("sidebar-compact-rows", json!(true)),
            ("activity-strip-visible", json!(false)),
            ("plugin-status", json!(false)),
            ("density", json!("compact")),
            ("slot.threads", json!("kagan")),
        ],
    );
    wait_until(cx, |cx| {
        cx.update(|cx| {
            let state = ThemeState::global(cx);
            kagan.read(cx).left_open()
                && kagan.read(cx).right_open()
                && (kagan.read(cx).left_width_now() - 220.).abs() < 1.
                && state.read(cx).density == Density::Compact
        })
    });
    assert_eq!(preset_label(cx, window).as_deref(), Some("Focus"));
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    wait_until(cx, |cx| {
        shows(cx, window, "sidebar-pane") && shows(cx, window, "right-sidebar")
    });
    assert_preset_chrome(cx, window, &kagan);
    crate::tests::kagan::press_key(cx, window, "secondary-shift-y");
    assert!(
        !shows(cx, window, "activity-strip"),
        "activityStrip.visible false hides the strip even with the log open"
    );
    crate::tests::kagan::press_key(cx, window, "secondary-shift-y");
    click(cx, window, "settings-door");
    click(cx, window, "settings-section-appearance");
    assert_eq!(preset_label(cx, window).as_deref(), Some("Focus"));
    click(cx, window, "layout-reset");
    wait_for_saved(
        cx,
        &[
            ("main.left-width", json!(256.)),
            ("main.right-width", json!(280.)),
            ("main.left-sidebar", json!(true)),
            ("drawer-default-open", json!(false)),
            ("sidebar-compact-rows", json!(false)),
            ("activity-strip-visible", json!(true)),
            ("plugin-status", json!(true)),
            ("density", json!("default")),
            ("slot.threads", json!("kagan")),
        ],
    );
    wait_for_density(cx, Density::Default);
    assert_eq!(preset_label(cx, window).as_deref(), Some("Built-in"));
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    wait_until(cx, |cx| {
        shows(cx, window, "sidebar-pane") && (pane_width(cx, window) - 256.).abs() < 1.
    });
    assert_eq!(
        cx.update(|cx| Kagan::thread_row_height(cx)),
        cx.update(|cx| crate::theme::row_height(cx)),
        "reset turns compact rows off"
    );
    crate::tests::kagan::press_key(cx, window, "secondary-shift-y");
    wait_until(cx, |cx| {
        shows(cx, window, "activity-strip") && shows(cx, window, "activity-log")
    });
}

#[gpui::test]
fn the_builtin_preset_is_checked_and_reset_is_off_until_another_is_chosen(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    write_layout_files(data.path());
    open_settings(cx, window);
    click(cx, window, "settings-section-appearance");
    assert_eq!(disabled_of(cx, window, "layout-reset"), Some(true));
    click(cx, window, "layout-preset");
    assert_eq!(
        selected_of(cx, window, "layout-preset-builtin"),
        Some(true),
        "Built-in is checked while no preset file is chosen"
    );
    click(cx, window, "layout-preset-focus");
    assert_eq!(preset_label(cx, window).as_deref(), Some("Focus"));
    assert_eq!(
        disabled_of(cx, window, "layout-reset"),
        Some(false),
        "Reset turns on once another preset is chosen"
    );
    click(cx, window, "layout-preset");
    click(cx, window, "layout-preset-builtin");
    assert_eq!(preset_label(cx, window).as_deref(), Some("Built-in"));
    assert_eq!(disabled_of(cx, window, "layout-reset"), Some(true));
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
}

#[gpui::test]
fn the_layouts_folder_door_makes_and_opens_the_folder(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let path = data.path().join("layouts");
    open_settings(cx, window);
    click(cx, window, "settings-section-appearance");
    assert!(shows(cx, window, "layout-folder"));
    click(cx, window, "layout-folder");
    assert!(path.is_dir());
    let url = cx.opened_url().unwrap_or_default();
    assert!(
        url.starts_with("file://") && url.ends_with("/layouts"),
        "{url}"
    );
}

#[gpui::test]
fn selecting_an_empty_preset_repaints_the_picker_label(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    write_layout_files(data.path());
    open_settings(cx, window);
    click(cx, window, "settings-section-appearance");
    assert_eq!(preset_label(cx, window).as_deref(), Some("Built-in"));
    let notified = Rc::new(Cell::new(0));
    let seen = notified.clone();
    let _repaint = cx.update(|cx| cx.observe(&kagan, move |_, _| seen.set(seen.get() + 1)));
    cx.update(|cx| Kagan::select_layout_preset_for_test(Some("quiet"), cx));
    cx.run_until_parked();
    assert!(notified.get() > 0, "selecting a preset repaints Kagan");
    wait_until(cx, |cx| {
        preset_label(cx, window).as_deref() == Some("quiet")
    });
    click(cx, window, "layout-preset");
    click(cx, window, "layout-preset-quiet");
    cx.update(|cx| Kagan::select_layout_preset_for_test(None, cx));
    wait_until(cx, |cx| {
        preset_label(cx, window).as_deref() == Some("Built-in")
    });
    click(cx, window, "layout-reset");
    wait_until(cx, |cx| {
        preset_label(cx, window).as_deref() == Some("Built-in")
    });
}

fn assert_preset_chrome(cx: &mut TestAppContext, window: AnyWindowHandle, kagan: &Entity<Kagan>) {
    let sidebar = pane_width(cx, window);
    assert!(
        (sidebar - 220.).abs() < 1.,
        "the sidebar took the preset width, got {sidebar}"
    );
    let drawer = f32::from(bounds_of(cx, window, "right-sidebar").size.width);
    let right = cx.update(|cx| kagan.read(cx).right_width_now(cx));
    assert!((right - 360.).abs() < 1., "drawer width {right}");
    let inset = cx.update(|cx| crate::theme::space(crate::theme::SpaceStep::Sm, cx));
    let expected = right + (crate::design::fixed::PAGE_INSET - inset);
    assert!(
        (drawer - expected).abs() < 1.,
        "the drawer took the preset width, got {drawer}, expected {expected}"
    );
    assert_eq!(
        cx.update(|cx| crate::theme::row_height(cx)),
        21.,
        "the compact density scales the row height"
    );
    assert_eq!(
        cx.update(|cx| Kagan::thread_row_height(cx)),
        cx.update(|cx| crate::theme::control_height(cx)),
        "compactRows shrinks thread rows to the control height"
    );
}
