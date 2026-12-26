use std::time::Duration;

use gpui::{AnyWindowHandle, AppContext as _, ElementId, TestAppContext, px, size};
use kg_domain::{FIXED_KEYS, KeyPlatform, KeymapOp, Op};

use super::{aria_label, bound_keycap, keyboard_with_navigator, run_op, tab_to, try_op};
use crate::tests::kagan::{
    bounds_of, chord, click, label, open, open_settings, present, press_key, pressed, shows,
    shows_within, wait_until,
};
use crate::tests::sidebar::layout::span;

// A key as the recorder keeps it: what the person pressed, spelled by this machine.
fn recorded(key: &str) -> String {
    crate::keys::parse_key(key)
        .expect("the key parses")
        .unparse(crate::keys::host_os())
}

fn binding(cx: &mut TestAppContext, action: &str) -> Option<String> {
    cx.update(|cx| {
        kg_core::Workspace::global(cx)
            .read(cx)
            .keymap()
            .binding(action)
            .map(str::to_owned)
    })
}

// The row's keys are its one control: a click starts the recorder.
fn record(cx: &mut TestAppContext, window: AnyWindowHandle, row: &str) {
    click(cx, window, &format!("shortcut-{row}"));
    cx.run_until_parked();
}

fn line_height(cx: &mut TestAppContext, window: AnyWindowHandle, row: &str) -> f32 {
    cx.update_window(window, |_, window, _| {
        f32::from(
            crate::ui_registry::find(
                window,
                &ElementId::Name(format!("setting-row-{row}").into()),
            )
            .unwrap()
            .bounds
            .size
            .height,
        )
    })
    .unwrap()
}

#[gpui::test]
fn leaving_settings_at_the_minimum_brings_back_the_window_layout(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.simulate_window_resize(window, size(px(696.), px(720.)));
    cx.run_until_parked();
    cx.simulate_keystrokes(window, &chord("OpenSettings"));
    cx.run_until_parked();
    // At the narrowest window both tools and the row's keys stay inside the page.
    click(cx, window, "settings-section-keyboard");
    let (page_x, page_width) = span(cx, window, "settings-page").unwrap();
    for id in [
        "shortcuts-search",
        "shortcuts-filter",
        "shortcut-NewThread",
        "shortcut-NewThread-menu",
    ] {
        let field = cx
            .update_window(window, |_, window, _| {
                crate::ui_registry::bounds(window, id)
                    .unwrap_or_else(|| panic!("{id} did not draw"))
            })
            .unwrap();
        assert!(
            f32::from(field.origin.x) >= page_x
                && f32::from(field.origin.x + field.size.width) <= page_x + page_width,
            "{id} is outside the page at 696x720: {field:?} in {page_x}..{}",
            page_x + page_width
        );
    }
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    assert!(
        !shows(cx, window, "settings-page"),
        "escape kept settings open"
    );
    assert!(
        shows(cx, window, "project-prj_kagan"),
        "the list came back at the minimum"
    );
    let (_, center) = span(cx, window, "center").unwrap();
    assert!(
        center >= 460.,
        "center {center} after settings at the minimum"
    );
}

#[gpui::test]
fn the_keyboard_page_says_a_shortcut_click_rebinds_it(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-keyboard");
    assert_eq!(
        label(cx, window, "shortcuts-hint"),
        "Click a shortcut to rebind it."
    );
}

#[gpui::test]
fn the_keyboard_page_shows_bound_keycaps_only(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-keyboard");
    record(cx, window, "NewThread");
    cx.simulate_keystrokes(window, "escape");
    assert!(shows(cx, window, "setting-row-NewThread"));
    assert!(!present(cx, window, "setting-row-NewThread-note"));
    assert_eq!(
        aria_label(cx, window, "setting-row-NewThread").as_deref(),
        Some("New thread")
    );
    assert_eq!(
        aria_label(cx, window, "shortcut-NewThread").as_deref(),
        Some(bound_keycap(cx, "NewThread").as_str())
    );
    for absent in ["OpenPalette", "ShowHelp", "NextFile", "PrevFile"] {
        assert!(
            !present(cx, window, &format!("setting-row-{absent}")),
            "{absent} is not bound"
        );
    }
    assert!(
        present(cx, window, "setting-row-CheckForUpdates"),
        "a shortcut with no key is listed"
    );
    assert_eq!(
        aria_label(cx, window, "shortcut-CheckForUpdates").as_deref(),
        Some("Not set")
    );
    assert!(
        !present(cx, window, "setting-row-Zoom"),
        "Zoom is a menu action with no row"
    );
}

// Every key row is one fixed line, on the same list, whatever it holds.
#[gpui::test]
fn every_key_row_is_one_fixed_line(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-keyboard");
    for (section, row) in [
        ("window", "NewThread"),
        ("thread", "StopThread"),
        ("new-thread", "UseProjectFolder"),
        ("review", "NextChange"),
        ("saved-prompts", "NewSavedPrompt"),
    ] {
        let height = line_height(cx, window, row);
        assert!(
            (height - 36.).abs() < 0.5,
            "{row} is {height} px, not the 36-point key row"
        );
        let inside = cx
            .update_window(window, |_, window, _| {
                crate::ui_registry::find(
                    window,
                    &ElementId::Name(format!("setting-row-{row}").into()),
                )
                .unwrap()
                .path
                .iter()
                .any(|id| {
                    *id == ElementId::Name(format!("settings-group-shortcuts-{section}").into())
                })
            })
            .unwrap();
        assert!(inside, "{row} is not in its own group");
    }
    assert!(
        (line_height(cx, window, "CheckForUpdates") - 36.).abs() < 0.5,
        "a row with no key is not the same height"
    );
}

// A keycap is 24 points high and at least 28 wide, and Enter starts the recorder on it.
#[gpui::test]
fn a_keycap_is_a_button_and_enter_records(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-keyboard");
    let bounds = cx
        .update_window(window, |_, window, _| {
            crate::ui_registry::bounds(window, "shortcut-NewThread").expect("the keys draw")
        })
        .unwrap();
    assert_eq!(bounds.size.height, px(24.), "the keycap is not 24 high");
    assert!(
        bounds.size.width >= px(28.),
        "the keycap is {} wide, under 28",
        bounds.size.width
    );
    record(cx, window, "NewThread");
    assert_eq!(
        aria_label(cx, window, "shortcut-NewThread").as_deref(),
        Some("Press a key")
    );
    cx.simulate_keystrokes(window, "escape");
    press_key(cx, window, "enter");
    assert_eq!(
        aria_label(cx, window, "shortcut-NewThread").as_deref(),
        Some("Press a key"),
        "Enter did not start the recorder"
    );
}

#[gpui::test]
fn the_recorder_waits_for_a_second_key_and_saves_a_chord(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-keyboard");
    record(cx, window, "NewThread");
    cx.simulate_keystrokes(window, "cmd-k");
    cx.simulate_keystrokes(window, "cmd-n");
    cx.run_until_parked();
    assert_eq!(
        binding(cx, "NewThread").as_deref(),
        Some(format!("{} {}", recorded("cmd-k"), recorded("cmd-n")).as_str())
    );
    let label = aria_label(cx, window, "shortcut-NewThread");
    assert!(
        label.as_ref().is_some_and(|label| label.contains(' ')),
        "the row did not draw both keys: {label:?}"
    );
}

#[gpui::test]
fn the_recorder_saves_one_key_after_its_wait(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-keyboard");
    record(cx, window, "NewThread");
    cx.simulate_keystrokes(window, "f10");
    cx.executor().advance_clock(Duration::from_millis(1100));
    cx.run_until_parked();
    assert_eq!(binding(cx, "NewThread").as_deref(), Some("f10"));
}

// The recording cap is dashed under the ring, and one 11 point line under the row says what to
// press and that Escape cancels.
#[gpui::test]
fn the_recording_cap_and_its_line_say_what_to_press(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-keyboard");
    record(cx, window, "NewThread");
    assert_eq!(
        label(cx, window, "setting-row-NewThread-note"),
        "Press a key, Escape cancels."
    );
    assert!(
        present(cx, window, "shortcut-NewThread-0"),
        "the cap that waits for a key did not draw"
    );
    let waiting = cx
        .update_window(window, |_, window, _| {
            crate::ui_registry::bounds(window, "shortcut-NewThread-0")
        })
        .unwrap()
        .expect("the waiting cap");
    assert_eq!(waiting.size.height, px(24.));

    cx.simulate_keystrokes(window, "cmd-k");
    assert_eq!(
        label(cx, window, "setting-row-NewThread-note"),
        "Press the next key, Escape cancels."
    );
    assert_eq!(
        aria_label(cx, window, "shortcut-NewThread").as_deref(),
        Some("Press the next key")
    );
    let first = cx
        .update_window(window, |_, window, _| {
            crate::ui_registry::bounds(window, "shortcut-NewThread-0")
        })
        .unwrap()
        .expect("the first key's cap");
    let next = cx
        .update_window(window, |_, window, _| {
            crate::ui_registry::bounds(window, "shortcut-NewThread-next")
        })
        .unwrap()
        .expect("the waiting cap");
    assert_eq!(
        f32::from(next.origin.x - (first.origin.x + first.size.width)),
        4.,
        "the second cap is not 4 points after the first"
    );
}

#[gpui::test]
fn escape_restores_the_old_key(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-keyboard");
    let before = aria_label(cx, window, "shortcut-NewThread");
    record(cx, window, "NewThread");
    cx.simulate_keystrokes(window, "cmd-k");
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    assert_eq!(aria_label(cx, window, "shortcut-NewThread"), before);
    assert_eq!(binding(cx, "NewThread"), None, "escape saved a key");
    assert!(!present(cx, window, "setting-row-NewThread-note"));
}

fn open_conflict(cx: &mut TestAppContext, window: gpui::AnyWindowHandle) -> String {
    open_settings(cx, window);
    click(cx, window, "settings-section-keyboard");
    record(cx, window, "NewThread");
    let taken_key = chord("ToggleSidebar");
    cx.simulate_keystrokes(window, &taken_key);
    cx.executor().advance_clock(Duration::from_millis(1100));
    cx.run_until_parked();
    wait_until(cx, |cx| present(cx, window, "shortcut-NewThread-use"));
    taken_key
}

// A key another command holds is a decision, not a failure: the row says whose it is in the
// needs tone and offers Use anyway and Cancel.
#[gpui::test]
fn a_conflict_offers_use_anyway_and_cancel(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let taken_key = open_conflict(cx, window);
    assert_eq!(
        label(cx, window, "setting-row-NewThread-note"),
        format!(
            "{} would leave Show or hide left sidebar with no key.",
            super::keycap(&taken_key)
        )
    );
    assert!(present(cx, window, "shortcut-NewThread-cancel"));
    assert_eq!(
        aria_label(cx, window, "shortcut-NewThread").as_deref(),
        Some(super::keycap(&taken_key).as_str()),
        "the cap does not show the key Use anyway would set"
    );

    // Cancel leaves both commands as they were.
    click(cx, window, "shortcut-NewThread-cancel");
    cx.run_until_parked();
    assert!(!present(cx, window, "setting-row-NewThread-note"));
    assert_eq!(binding(cx, "NewThread"), None);
    assert_eq!(binding(cx, "ToggleSidebar"), None);
    assert_eq!(
        aria_label(cx, window, "shortcut-ToggleSidebar").as_deref(),
        Some(bound_keycap(cx, "ToggleSidebar").as_str()),
        "Cancel took the other command's key"
    );
}

// A take of a two-key chord draws both of its caps, in the waiting look, 4 apart.
#[gpui::test]
fn a_take_of_a_chord_draws_both_caps(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    run_op(
        cx,
        Op::Keymap(KeymapOp::Set {
            action: "ToggleSidebar".into(),
            key: "cmd-k cmd-j".into(),
            reset: false,
            replace: false,
        }),
    );
    open_settings(cx, window);
    click(cx, window, "settings-section-keyboard");
    record(cx, window, "NewThread");
    cx.simulate_keystrokes(window, "cmd-k");
    cx.simulate_keystrokes(window, "cmd-j");
    cx.executor().advance_clock(Duration::from_millis(1100));
    cx.run_until_parked();
    wait_until(cx, |cx| present(cx, window, "shortcut-NewThread-use"));
    let first = bounds_of(cx, window, "shortcut-NewThread-0");
    let second = bounds_of(cx, window, "shortcut-NewThread-1");
    assert_eq!(first.size.height, px(24.));
    assert_eq!(second.size.height, px(24.));
    assert_eq!(
        f32::from(second.origin.x - (first.origin.x + first.size.width)),
        4.,
        "the second cap is not 4 points after the first"
    );
    assert_eq!(
        aria_label(cx, window, "shortcut-NewThread").as_deref(),
        Some(super::keycap("cmd-k cmd-j").as_str())
    );
}

// The `…` draws on the row whose keys have the keyboard, or under the pointer, and its slot stays
// at rest, so thirty rows do not draw thirty ellipses and the keys never move.
#[gpui::test]
fn a_rows_actions_draw_only_on_the_row_in_use(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-keyboard");
    let keys = bounds_of(cx, window, "shortcut-NewThread");
    assert!(
        !shows(cx, window, "shortcut-NewThread-menu-slot"),
        "the row drew its Reset and Remove at rest, on every row"
    );
    tab_to(cx, window, "shortcut-NewThread");
    assert!(
        shows(cx, window, "shortcut-NewThread-menu-slot"),
        "the row lost its actions while its keys had the keyboard"
    );
    assert_eq!(
        bounds_of(cx, window, "shortcut-NewThread"),
        keys,
        "the keys moved when the menu appeared"
    );
}

// Recording a row's own default key is no change: no Reset in `…`, and not under Changed.
#[gpui::test]
fn a_key_equal_to_the_default_is_no_change(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-keyboard");
    let default = chord("NewThread");
    record(cx, window, "NewThread");
    cx.simulate_keystrokes(window, &default);
    cx.executor().advance_clock(Duration::from_millis(1100));
    cx.run_until_parked();
    assert_eq!(
        aria_label(cx, window, "shortcut-NewThread").as_deref(),
        Some(bound_keycap(cx, "NewThread").as_str())
    );
    click(cx, window, "shortcut-NewThread-menu");
    cx.run_until_parked();
    assert!(
        !present(cx, window, "shortcut-NewThread-reset"),
        "a key equal to the default offered Reset"
    );
    assert!(
        present(cx, window, "shortcut-NewThread-remove"),
        "a default row lost its Remove"
    );
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    click(cx, window, "shortcuts-filter-changed");
    cx.run_until_parked();
    assert!(
        !present(cx, window, "setting-row-NewThread"),
        "a key equal to the default was listed as changed"
    );
}

// Reopening Settings clears the Changed choice with the searches.
#[gpui::test]
fn reopening_settings_clears_the_changed_choice(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-keyboard");
    click(cx, window, "shortcuts-filter-changed");
    cx.run_until_parked();
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    open_settings(cx, window);
    cx.run_until_parked();
    assert!(
        present(cx, window, "setting-row-NewThread"),
        "the list opened on the last visit's Changed choice"
    );
}

#[gpui::test]
fn use_anyway_frees_the_other_command_and_says_so(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let taken_key = open_conflict(cx, window);
    click(cx, window, "shortcut-NewThread-use");
    wait_until(cx, |cx| binding(cx, "NewThread").is_some());
    assert_eq!(
        binding(cx, "NewThread").as_deref(),
        Some(recorded(&taken_key).as_str())
    );
    assert_eq!(binding(cx, "ToggleSidebar").as_deref(), Some(""));
    wait_until(cx, |cx| {
        label(cx, window, "setting-row-NewThread-note")
            == "Show or hide left sidebar has no key now."
    });
}

// The `…` holds Reset to default only when the key differs from the default, and Remove only
// while the row has a key.
#[gpui::test]
fn the_menu_holds_reset_and_remove_as_the_row_needs_them(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-keyboard");
    click(cx, window, "shortcut-NewThread-menu");
    cx.run_until_parked();
    assert!(
        present(cx, window, "shortcut-NewThread-remove"),
        "a bound row has no Remove"
    );
    assert!(
        !present(cx, window, "shortcut-NewThread-reset"),
        "a default row offered Reset"
    );
    click(cx, window, "shortcut-NewThread-remove");
    cx.run_until_parked();
    assert_eq!(binding(cx, "NewThread").as_deref(), Some(""));
    click(cx, window, "shortcut-NewThread-menu");
    cx.run_until_parked();
    assert!(
        present(cx, window, "shortcut-NewThread-reset"),
        "a changed row has no Reset"
    );
    assert!(
        !present(cx, window, "shortcut-NewThread-remove"),
        "a row with no key offered Remove"
    );
    click(cx, window, "shortcut-NewThread-reset");
    cx.run_until_parked();
    assert_eq!(binding(cx, "NewThread"), None);
    assert_eq!(
        aria_label(cx, window, "shortcut-NewThread").as_deref(),
        Some(bound_keycap(cx, "NewThread").as_str())
    );
}

// Shift+F10 is the keyboard's door to the same menu the `…` opens.
#[gpui::test]
fn shift_f10_opens_the_rows_menu(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-keyboard");
    record(cx, window, "NewThread");
    cx.simulate_keystrokes(window, "escape");
    press_key(cx, window, "shift-f10");
    cx.run_until_parked();
    assert!(
        present(cx, window, "shortcut-NewThread-remove"),
        "Shift+F10 did not open the row's menu"
    );
}

// The filter is one segmented choice beside the page's own search, and neither jumps sections.
#[gpui::test]
fn the_changed_filter_lists_only_the_keys_the_person_changed(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-keyboard");
    assert!(present(cx, window, "setting-row-NewThread"));
    click(cx, window, "shortcuts-filter-changed");
    cx.run_until_parked();
    assert!(
        !present(cx, window, "setting-row-NewThread"),
        "a default key survived the Changed filter"
    );
    assert_eq!(
        label(cx, window, "setting-row-shortcuts-none-note"),
        "No shortcut is changed."
    );
    click(cx, window, "shortcuts-filter-all");
    run_op(
        cx,
        Op::Keymap(KeymapOp::Set {
            action: "NewThread".into(),
            key: "f10".into(),
            reset: false,
            replace: false,
        }),
    );
    click(cx, window, "shortcuts-filter-changed");
    cx.run_until_parked();
    assert!(
        present(cx, window, "setting-row-NewThread"),
        "the changed key is not listed"
    );
    assert!(
        !present(cx, window, "setting-row-StopThread"),
        "an unchanged key is listed"
    );
}

#[gpui::test]
fn the_shortcuts_search_narrows_the_list_in_place(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-keyboard");
    click(cx, window, "shortcuts-search");
    cx.simulate_input(window, "stop thread");
    cx.run_until_parked();
    assert!(present(cx, window, "setting-row-StopThread"));
    assert!(
        !present(cx, window, "setting-row-NewThread"),
        "a row the search does not match is listed"
    );
    assert!(
        shows(cx, window, "settings-page"),
        "the search left the page"
    );
    assert_eq!(
        aria_label(cx, window, "settings-section-heading").as_deref(),
        None,
        "the page heading took a label"
    );
    cx.simulate_input(window, "zzz");
    cx.run_until_parked();
    assert_eq!(
        label(cx, window, "setting-row-shortcuts-none-note"),
        "No shortcut matches."
    );
}

#[gpui::test]
fn every_keyboard_row_is_one_tab_stop(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-keyboard");
    record(cx, window, "NewThread");
    cx.simulate_keystrokes(window, "escape");
    // Tab walks the rows in order and skips each row's menu.
    let expected = [
        "shortcut-NextThread",
        "shortcut-PreviousThread",
        "shortcut-NextThreadNeedingYou",
        "shortcut-PreviousThreadNeedingYou",
    ];
    for next in expected {
        cx.simulate_keystrokes(window, "tab");
        cx.run_until_parked();
        assert_eq!(
            crate::tests::kagan::focused_name(cx, window).as_deref(),
            Some(next),
            "Tab did not land on {next}"
        );
    }
}

// The Keymap file group's buttons sit below the shortcuts, so a Tab onto one must scroll the page
// to it: the button tracks the same handle the wrapper reports.
#[gpui::test]
fn tabbing_to_the_keymap_file_buttons_brings_them_into_view(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-keyboard");
    cx.simulate_window_resize(window, size(px(696.), px(260.)));
    cx.run_until_parked();
    click(cx, window, "shortcuts-search");
    cx.simulate_input(window, "zzz");
    cx.run_until_parked();
    let reset = "shortcut-keymap-reset-reset";
    assert!(
        !shows(cx, window, reset),
        "Reset all is already on screen, so this test proves nothing"
    );
    tab_to(cx, window, reset);
    assert!(
        shows(cx, window, reset),
        "Tab landed on Reset all below the fold without scrolling to it"
    );
}

#[gpui::test]
fn a_refused_fixed_key_says_why_and_offers_no_take(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-keyboard");
    record(cx, window, "NewThread");
    let quit = FIXED_KEYS
        .iter()
        .find(|key| key.name == "Quit kagan")
        .expect("Quit is a fixed key");
    cx.simulate_keystrokes(window, quit.chord(KeyPlatform::host()));
    cx.executor().advance_clock(Duration::from_millis(1100));
    cx.run_until_parked();
    assert!(
        present(cx, window, "setting-row-NewThread-note"),
        "the refusal left no note"
    );
    let note = label(cx, window, "setting-row-NewThread-note");
    assert!(note.contains("fixed system key"), "{note:?}");
    assert!(
        !present(cx, window, "shortcut-NewThread-use"),
        "a fixed key offered Use anyway"
    );
}

#[gpui::test]
fn a_saved_fixed_key_is_not_bound_and_its_row_says_why(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let quit = FIXED_KEYS
        .iter()
        .find(|key| key.name == "Quit kagan")
        .expect("Quit is a fixed key");
    let chord = quit.chord(KeyPlatform::host());
    std::fs::write(
        data.path().join("keymap.json"),
        serde_json::json!({
            "version": 1,
            "bindings": { "saved-prompts": { "NewSavedPrompt": chord } }
        })
        .to_string(),
    )
    .unwrap();
    cx.update(|cx| kg_core::Workspace::global(cx).update(cx, kg_core::Workspace::reload_keymap));
    open_settings(cx, window);
    click(cx, window, "settings-section-keyboard");
    record(cx, window, "NewSavedPrompt");
    cx.simulate_keystrokes(window, "escape");
    let note = label(cx, window, "setting-row-NewSavedPrompt-note");
    assert!(
        note.contains("belongs to Quit kagan, a fixed system key"),
        "{note:?}"
    );
    let key = aria_label(cx, window, "shortcut-NewSavedPrompt");
    assert_eq!(
        key.as_deref(),
        Some(bound_keycap(cx, "NewSavedPrompt").as_str())
    );
    // A saved chord a fixed key owns is still a change the person made: the file holds it, so the
    // row offers Reset and Changed lists it, even though the window never binds it.
    click(cx, window, "shortcut-NewSavedPrompt-menu");
    cx.run_until_parked();
    assert!(
        present(cx, window, "shortcut-NewSavedPrompt-reset"),
        "a saved chord a fixed key owns offered no Reset"
    );
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    click(cx, window, "shortcuts-filter-changed");
    cx.run_until_parked();
    assert!(
        present(cx, window, "setting-row-NewSavedPrompt"),
        "a saved chord a fixed key owns is missing from Changed"
    );
    click(cx, window, "shortcuts-filter-all");
    cx.run_until_parked();

    // A save the same fixed key refuses says it once, not on top of the row's own note.
    record(cx, window, "NewSavedPrompt");
    cx.simulate_keystrokes(window, chord);
    cx.executor().advance_clock(Duration::from_millis(1100));
    cx.run_until_parked();
    assert_eq!(
        label(cx, window, "setting-row-NewSavedPrompt-note"),
        format!(
            "{} belongs to Quit kagan, a fixed system key.",
            super::keycap(chord)
        )
    );
}

#[gpui::test]
fn a_saved_prompt_key_cannot_take_a_fixed_key(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-keyboard");
    record(cx, window, "NewSavedPrompt");
    let quit = FIXED_KEYS
        .iter()
        .find(|key| key.name == "Quit kagan")
        .expect("Quit is a fixed key");
    cx.simulate_keystrokes(window, quit.chord(KeyPlatform::host()));
    cx.executor().advance_clock(Duration::from_millis(1100));
    cx.run_until_parked();
    let note = label(cx, window, "setting-row-NewSavedPrompt-note");
    assert!(note.contains("fixed system key"), "{note:?}");
    assert!(
        !present(cx, window, "shortcut-NewSavedPrompt-use"),
        "a fixed key offered Use anyway on a deeper surface"
    );
}

#[gpui::test]
fn the_keyboard_page_lists_each_plugin_command_once(cx: &mut TestAppContext) {
    let (window, _data) = keyboard_with_navigator(cx);
    for command in [
        "show", "probe", "panel", "project", "clash", "chord", "prefixed",
    ] {
        let id = format!("shortcut-plugin-dev.kagan.navigator-{command}");
        assert!(present(cx, window, &id), "{id} is missing");
        assert!(aria_label(cx, window, &id).is_some(), "{id} has no label");
    }
    assert_eq!(
        aria_label(cx, window, "shortcut-plugin-dev.kagan.navigator-show").as_deref(),
        Some(super::keycap("secondary-alt-y").as_str())
    );
}

#[gpui::test]
fn a_plugin_command_key_is_not_offered_as_a_take(cx: &mut TestAppContext) {
    let (window, _data) = keyboard_with_navigator(cx);
    record(cx, window, "NewThread");
    cx.simulate_keystrokes(window, &pressed("secondary-alt-y"));
    cx.executor().advance_clock(Duration::from_millis(1100));
    cx.run_until_parked();
    let note = label(cx, window, "setting-row-NewThread-note");
    assert!(
        note.contains("Show in Navigator is a plugin command"),
        "{note:?}"
    );
    assert!(
        !present(cx, window, "shortcut-NewThread-use"),
        "a plugin command key offered Use anyway"
    );
}

#[gpui::test]
fn a_stale_recorder_timer_does_not_finish_a_new_recording_early(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-keyboard");
    record(cx, window, "NewThread");
    cx.simulate_keystrokes(window, "cmd-k");
    // The first recording's timer is still alive when the second recording begins.
    cx.executor().advance_clock(Duration::from_millis(600));
    cx.run_until_parked();
    click(cx, window, "settings-section-general");
    click(cx, window, "settings-section-keyboard");
    record(cx, window, "NewThread");
    cx.simulate_keystrokes(window, "cmd-j");
    cx.executor().advance_clock(Duration::from_millis(500));
    cx.run_until_parked();
    assert_eq!(
        binding(cx, "NewThread"),
        None,
        "a stale timer saved the first key of the new chord"
    );
    cx.simulate_keystrokes(window, "cmd-n");
    cx.run_until_parked();
    assert_eq!(
        binding(cx, "NewThread").as_deref(),
        Some(format!("{} {}", recorded("cmd-j"), recorded("cmd-n")).as_str())
    );
}

#[gpui::test]
fn reset_this_context_drops_only_that_context(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    for (action, key) in [("NewThread", "alt-j"), ("NewSavedPrompt", "f9")] {
        run_op(
            cx,
            Op::Keymap(KeymapOp::Set {
                action: action.into(),
                key: key.into(),
                reset: false,
                replace: false,
            }),
        );
    }
    open_settings(cx, window);
    click(cx, window, "settings-section-keyboard");
    click(cx, window, "keymap-reset-context-select");
    press_key(cx, window, "down");
    press_key(cx, window, "enter");
    cx.run_until_parked();
    click(cx, window, "shortcut-keymap-reset-context-reset");
    cx.run_until_parked();
    let (window_key, prompt_key) = (binding(cx, "NewThread"), binding(cx, "NewSavedPrompt"));
    assert_eq!(window_key, None, "the window context was not reset");
    assert!(prompt_key.is_some(), "another context was reset too");
}

#[gpui::test]
fn an_unreadable_keymap_file_is_reported_where_it_is_fixed(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    std::fs::write(data.path().join("keymap.json"), "{").unwrap();
    cx.update(|cx| kg_core::Workspace::global(cx).update(cx, kg_core::Workspace::reload_keymap));
    open_settings(cx, window);
    click(cx, window, "settings-section-keyboard");
    assert!(present(cx, window, "setting-row-keymap-unreadable"));
    assert!(
        shows_within(
            cx,
            window,
            "setting-row-keymap-unreadable",
            "settings-group-keymap-error"
        ),
        "the damaged file is not at the top of Keyboard"
    );
    assert!(
        !shows_within(
            cx,
            window,
            "setting-row-keymap-unreadable",
            "settings-group-keymap-file"
        ),
        "the damaged file is still in the Keymap file group"
    );
    let note = label(cx, window, "setting-row-keymap-unreadable-note");
    assert!(note.contains("not a keymap"), "{note:?}");
    assert!(
        note.contains("defaults or the last keys kagan read"),
        "{note:?}"
    );
}

#[gpui::test]
fn the_context_picker_is_the_same_height_as_the_reset_button(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-keyboard");
    let picker = height_of(cx, window, "keymap-reset-context-select");
    let reset = height_of(cx, window, "shortcut-keymap-reset-context-reset");
    assert!(
        (picker - reset).abs() < 0.5,
        "picker {picker} px, reset {reset} px"
    );
    assert!((picker - 24.).abs() < 0.5, "picker {picker} px");
}

fn height_of(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) -> f32 {
    cx.update_window(window, |_, window, _| {
        f32::from(
            crate::ui_registry::find(window, &ElementId::Name(id.into()))
                .unwrap()
                .bounds
                .size
                .height,
        )
    })
    .unwrap()
}

#[gpui::test]
fn every_key_the_window_binds_is_refused_as_an_override(cx: &mut TestAppContext) {
    let (_kagan, _window, _data) = open(cx);
    let taken = cx.update(|cx| crate::plugins::keys::window_keys(cx));
    for (keys, by) in taken {
        // NewThread owns the action under test.
        if by == "NewThread" {
            continue;
        }
        let key = keys.join(" ");
        let refused = try_op(
            cx,
            Op::Keymap(KeymapOp::Set {
                action: "NewThread".into(),
                key: key.clone(),
                reset: false,
                replace: false,
            }),
        );
        assert!(refused.is_err(), "{key} is bound by {by} and was accepted");
    }
}

#[gpui::test]
fn the_reset_all_hint_names_the_control_a_plugin_row_draws(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-keyboard");
    assert_eq!(
        label(cx, window, "setting-row-keymap-reset-note"),
        "Drop every saved built-in key and use the defaults. A plugin command's key is changed or removed on its own row."
    );
}

// Two rows that both saved a fixed key are both unbound, so neither may print the "deeper surface
// wins" note: their bound defaults do not overlap.
#[gpui::test]
fn a_saved_fixed_key_prints_no_shadow_note(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let quit = FIXED_KEYS
        .iter()
        .find(|key| key.name == "Quit kagan")
        .expect("Quit is a fixed key");
    let chord = quit.chord(KeyPlatform::host());
    std::fs::write(
        data.path().join("keymap.json"),
        serde_json::json!({
            "version": 1,
            "bindings": {
                "window": { "OpenCommandList": chord },
                "saved-prompts": { "NewSavedPrompt": chord }
            }
        })
        .to_string(),
    )
    .unwrap();
    cx.update(|cx| kg_core::Workspace::global(cx).update(cx, kg_core::Workspace::reload_keymap));
    open_settings(cx, window);
    click(cx, window, "settings-section-keyboard");
    assert_eq!(
        label(cx, window, "setting-row-NewSavedPrompt-note"),
        format!(
            "{} belongs to Quit kagan, a fixed system key.",
            super::keycap(chord)
        )
    );
}

// A key two actions share in contexts that can both be open says which one gets it, in words a
// person can read.
#[gpui::test]
fn a_shared_key_says_the_screen_in_front_gets_it(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-keyboard");
    let note = aria_label(cx, window, "setting-row-UseBuiltInChat-note").unwrap_or_default();
    assert!(note.contains("is also New saved prompt"), "{note}");
    assert!(
        note.contains("The screen in front gets the key"),
        "the shared-key rule is jargon: {note}"
    );
    assert!(!note.contains("deeper surface"), "{note}");
}

// A Tab stop brings its whole row into the page, the note under it included: the page moves by
// the row, not by the control alone.
#[gpui::test]
fn tabbing_to_reset_all_brings_its_note_into_view(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-keyboard");
    cx.simulate_window_resize(window, size(px(696.), px(260.)));
    cx.run_until_parked();
    click(cx, window, "shortcuts-search");
    cx.simulate_input(window, "zzz");
    cx.run_until_parked();
    tab_to(cx, window, "shortcut-keymap-reset-reset");
    assert_row_in_view(cx, window, "setting-row-keymap-reset");
}

// The same for a General row whose switch is shorter than the sentence under it.
#[gpui::test]
fn tabbing_to_a_general_row_brings_its_note_into_view(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-general");
    cx.simulate_window_resize(window, size(px(696.), px(260.)));
    cx.run_until_parked();
    tab_to(cx, window, "confirm-archive");
    assert_row_in_view(cx, window, "setting-row-confirm-archive");
}

fn assert_row_in_view(cx: &mut TestAppContext, window: AnyWindowHandle, row: &str) {
    let page = bounds_of(cx, window, "settings-page");
    let row_bounds = bounds_of(cx, window, row);
    let page_top = page.origin.y.as_f32();
    let page_bottom = page_top + page.size.height.as_f32();
    let top = row_bounds.origin.y.as_f32();
    let bottom = top + row_bounds.size.height.as_f32();
    assert!(
        top >= page_top - 0.5 && bottom <= page_bottom + 0.5,
        "{row} is cut by the page: {top}..{bottom} against {page_top}..{page_bottom}"
    );
}
