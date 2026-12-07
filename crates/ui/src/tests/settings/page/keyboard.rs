use std::time::Duration;

use gpui_kit::component::kbd::Kbd;
use gpui_kit::{AnyWindowHandle, AppContext as _, ElementId, TestAppContext, px, size};
use kg_domain::{FIXED_KEYS, KeyPlatform, KeymapOp, Op};

use super::{aria_label, bound_keycap, keyboard_with_navigator, run_op, try_op};
use crate::tests::kagan::{
    chord, click, label, open, present, press_key, pressed, shows, shows_within, wait_until,
};
use crate::tests::sidebar::layout::span;

// A key as the recorder keeps it: what the person pressed, spelled by this machine.
fn recorded(key: &str) -> String {
    kg_core::parse_key(key)
        .expect("the key parses")
        .unparse(kg_core::host_os())
}

#[gpui_kit::test]
fn leaving_settings_at_the_minimum_brings_back_the_window_layout(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.simulate_window_resize(window, size(px(696.), px(720.)));
    cx.run_until_parked();
    cx.simulate_keystrokes(window, &chord("OpenSettings"));
    cx.run_until_parked();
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

#[gpui_kit::test]
fn the_keyboard_page_shows_bound_keycaps_only(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    click(cx, window, "settings-gear");
    click(cx, window, "settings-section-keyboard");
    click(cx, window, "shortcut-NewThread");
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
        present(cx, window, "setting-row-RenameThread"),
        "a shortcut with no key is listed"
    );
    assert!(
        !present(cx, window, "setting-row-Zoom"),
        "Zoom is a menu action with no row"
    );
    assert!(!present(cx, window, "settings-heading-shortcuts"));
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

#[gpui_kit::test]
fn keyboard_groups_shortcuts_by_where_they_apply(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    click(cx, window, "settings-gear");
    click(cx, window, "settings-section-appearance");
    let text_size = height_of(cx, window, "setting-row-terminal-font-size");
    click(cx, window, "settings-section-keyboard");
    for (section, row) in [
        ("window", "NewThread"),
        ("thread", "StopThread"),
        ("new-thread", "UseProjectFolder"),
        ("review", "NextChange"),
    ] {
        let row = format!("setting-row-{row}");
        click(cx, window, &row);
        cx.update_window(window, |_, window, _| {
            let element =
                crate::ui_registry::find(window, &ElementId::Name(row.clone().into())).unwrap();
            let height = f32::from(element.bounds.size.height);
            // These rows are not last in their group, so the bottom border adds a pixel.
            // The reference is the terminal text size row, which is last in its group and
            // has no note. Only that row in Appearance has a note-free small-button layout.
            // If it stops being last or gains a note, this check must pick another reference.
            assert!(
                (height - text_size - 1.).abs() < 0.5,
                "{row} is {height} px; expected the terminal text size row ({text_size} px) plus its 1 px border. The reference row must stay last with no note."
            );
            assert!(
                element.path.iter().any(|id| *id
                    == ElementId::Name(format!("settings-group-shortcuts-{section}").into()))
            );
        })
        .unwrap();
    }
}

// A key the window binds, in any context, is refused as another shortcut's override: the table
// check and the menu bindings agree.
#[gpui_kit::test]
fn every_key_the_window_binds_is_refused_as_an_override(cx: &mut TestAppContext) {
    let (_kagan, _window, _data) = open(cx);
    let taken = cx.update(|cx| kg_plugins::keys::window_keys(cx));
    for (keys, by) in taken {
        // The inspector is a development binding, and NewThread owns the action under test.
        if by == "NewThread" || by == "inspector::ToggleInspector" {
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

#[gpui_kit::test]
fn the_recorder_waits_for_a_second_key_and_saves_a_chord(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    click(cx, window, "settings-gear");
    click(cx, window, "settings-section-keyboard");
    click(cx, window, "shortcut-NewThread-key");
    cx.simulate_keystrokes(window, "cmd-k");
    cx.simulate_keystrokes(window, "cmd-n");
    cx.run_until_parked();
    let binding = cx.update(|cx| {
        kg_core::Workspace::global(cx)
            .read(cx)
            .keymap()
            .binding("NewThread")
            .map(str::to_owned)
    });
    assert_eq!(
        binding.as_deref(),
        Some(format!("{} {}", recorded("cmd-k"), recorded("cmd-n")).as_str())
    );
    let label = aria_label(cx, window, "shortcut-NewThread");
    assert!(
        label.as_ref().is_some_and(|label| label.contains(' ')),
        "the row did not draw both keys: {label:?}"
    );
}

#[gpui_kit::test]
fn the_recorder_saves_one_key_after_its_wait(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    click(cx, window, "settings-gear");
    click(cx, window, "settings-section-keyboard");
    click(cx, window, "shortcut-NewThread-key");
    cx.simulate_keystrokes(window, "f10");
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(1100));
    cx.run_until_parked();
    let binding = cx.update(|cx| {
        kg_core::Workspace::global(cx)
            .read(cx)
            .keymap()
            .binding("NewThread")
            .map(str::to_owned)
    });
    assert_eq!(binding.as_deref(), Some("f10"));
}

#[gpui_kit::test]
fn a_refused_key_can_replace_the_other_shortcut(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    click(cx, window, "settings-gear");
    click(cx, window, "settings-section-keyboard");
    click(cx, window, "shortcut-NewThread-key");
    let taken_key = chord("ToggleSidebar");
    cx.simulate_keystrokes(window, &taken_key);
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(1100));
    cx.run_until_parked();
    wait_until(cx, |cx| present(cx, window, "shortcut-NewThread-replace"));
    click(cx, window, "shortcut-NewThread-replace");
    cx.run_until_parked();
    let (taken, old) = cx.update(|cx| {
        let map = kg_core::Workspace::global(cx).read(cx).keymap().clone();
        (
            map.binding("NewThread").map(str::to_owned),
            map.binding("ToggleSidebar").map(str::to_owned),
        )
    });
    assert_eq!(taken.as_deref(), Some(recorded(&taken_key).as_str()));
    assert_eq!(old.as_deref(), Some(""));
}

#[gpui_kit::test]
fn a_saved_shortcut_changes_the_keycap(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    run_op(
        cx,
        Op::Keymap(KeymapOp::Set {
            action: "NewThread".into(),
            key: "f10".into(),
            reset: false,
            replace: false,
        }),
    );
    click(cx, window, "settings-gear");
    click(cx, window, "settings-section-keyboard");
    click(cx, window, "shortcut-NewThread");
    assert_eq!(
        aria_label(cx, window, "shortcut-NewThread").as_deref(),
        Some(bound_keycap(cx, "NewThread").as_str())
    );
    assert_ne!(
        aria_label(cx, window, "shortcut-NewThread").as_deref(),
        Some("f10")
    );
}

#[gpui_kit::test]
fn a_built_in_shortcut_can_be_removed_and_keeps_no_key(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    click(cx, window, "settings-gear");
    click(cx, window, "settings-section-keyboard");
    click(cx, window, "shortcut-NewThread-remove");
    cx.run_until_parked();
    let binding = cx.update(|cx| {
        kg_core::Workspace::global(cx)
            .read(cx)
            .keymap()
            .binding("NewThread")
            .map(str::to_owned)
    });
    assert_eq!(binding.as_deref(), Some(""));
}

#[gpui_kit::test]
fn a_removed_built_in_shortcut_stays_listed_with_bind_and_reset(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    click(cx, window, "settings-gear");
    click(cx, window, "settings-section-keyboard");
    click(cx, window, "shortcut-NewThread-remove");
    cx.run_until_parked();
    assert!(
        present(cx, window, "shortcut-NewThread-key"),
        "the removed shortcut vanished from Settings"
    );
    assert_eq!(label(cx, window, "shortcut-NewThread-key"), "Bind");
    click(cx, window, "shortcut-NewThread-reset");
    cx.run_until_parked();
    assert_eq!(label(cx, window, "shortcut-NewThread-key"), "Change");
    let binding = cx.update(|cx| {
        kg_core::Workspace::global(cx)
            .read(cx)
            .keymap()
            .binding("NewThread")
            .map(str::to_owned)
    });
    assert_eq!(binding, None, "reset did not bring the default back");
}

#[gpui_kit::test]
fn the_recorder_shows_the_first_key_while_it_waits(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    click(cx, window, "settings-gear");
    click(cx, window, "settings-section-keyboard");
    click(cx, window, "shortcut-NewThread-key");
    cx.simulate_keystrokes(window, "cmd-k");
    let first = Kbd::format(&kg_core::parse_key("cmd-k").expect("cmd-k"));
    assert_eq!(
        aria_label(cx, window, "shortcut-NewThread").as_deref(),
        Some(first.as_str()),
        "the captured first key is not in the row"
    );
}

#[gpui_kit::test]
fn leaving_the_keyboard_section_stops_the_recorder(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    click(cx, window, "settings-gear");
    click(cx, window, "settings-section-keyboard");
    click(cx, window, "shortcut-NewThread-key");
    cx.simulate_keystrokes(window, "cmd-k");
    click(cx, window, "settings-section-general");
    cx.simulate_keystrokes(window, "cmd-j");
    cx.run_until_parked();
    let binding = cx.update(|cx| {
        kg_core::Workspace::global(cx)
            .read(cx)
            .keymap()
            .binding("NewThread")
            .map(str::to_owned)
    });
    assert_eq!(binding, None, "a key typed in another section was recorded");
}

#[gpui_kit::test]
fn a_fixed_system_key_is_refused_without_a_replace_button(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    click(cx, window, "settings-gear");
    click(cx, window, "settings-section-keyboard");
    click(cx, window, "shortcut-NewThread-key");
    let quit = FIXED_KEYS
        .iter()
        .find(|key| key.name == "Quit kagan")
        .expect("Quit is a fixed key");
    cx.simulate_keystrokes(window, quit.chord(KeyPlatform::host()));
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(1100));
    cx.run_until_parked();
    assert!(
        present(cx, window, "setting-row-NewThread-note"),
        "the refusal left no note"
    );
    let note = label(cx, window, "setting-row-NewThread-note");
    assert!(note.contains("fixed system key"), "{note:?}");
    assert!(
        !present(cx, window, "shortcut-NewThread-replace"),
        "a fixed key offers Replace"
    );
}

#[gpui_kit::test]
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
    click(cx, window, "settings-gear");
    click(cx, window, "settings-section-keyboard");
    click(cx, window, "shortcut-NewSavedPrompt");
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
    assert_ne!(
        key.as_deref(),
        Some(super::keycap(chord).as_str()),
        "the saved fixed key is bound anyway"
    );
    // A save the same fixed key refuses says it once, not on top of the row's own note.
    click(cx, window, "shortcut-NewSavedPrompt-key");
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

#[gpui_kit::test]
fn the_reset_all_hint_names_the_control_a_plugin_row_draws(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    click(cx, window, "settings-gear");
    click(cx, window, "settings-section-keyboard");
    assert_eq!(
        label(cx, window, "setting-row-keymap-reset-note"),
        "Drop every saved built-in key and use the defaults. A plugin command's key is changed or removed on its own row."
    );
}

// Two rows that both saved a fixed key are both unbound, so neither may print the "deeper surface
// wins" note: their bound defaults do not overlap.
#[gpui_kit::test]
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
    click(cx, window, "settings-gear");
    click(cx, window, "settings-section-keyboard");
    click(cx, window, "shortcut-NewSavedPrompt");
    assert_eq!(
        label(cx, window, "setting-row-NewSavedPrompt-note"),
        format!(
            "{} belongs to Quit kagan, a fixed system key.",
            super::keycap(chord)
        )
    );
}

#[gpui_kit::test]
fn a_saved_prompt_key_cannot_take_a_fixed_key(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    click(cx, window, "settings-gear");
    click(cx, window, "settings-section-keyboard");
    click(cx, window, "shortcut-NewSavedPrompt-key");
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
        !present(cx, window, "shortcut-NewSavedPrompt-replace"),
        "a fixed key offers Replace on a deeper surface"
    );
}

#[gpui_kit::test]
fn a_plugin_command_key_is_not_offered_as_replace(cx: &mut TestAppContext) {
    let (window, _data) = keyboard_with_navigator(cx);
    click(cx, window, "setting-row-NewThread");
    click(cx, window, "shortcut-NewThread-key");
    cx.simulate_keystrokes(window, &pressed("secondary-alt-y"));
    cx.executor().advance_clock(Duration::from_millis(1100));
    cx.run_until_parked();
    let note = label(cx, window, "setting-row-NewThread-note");
    assert!(
        note.contains("Show in Navigator is a plugin command"),
        "{note:?}"
    );
    assert!(
        !present(cx, window, "shortcut-NewThread-replace"),
        "a plugin command key offered Replace"
    );
}

#[gpui_kit::test]
fn a_stale_recorder_timer_does_not_finish_a_new_recording_early(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    click(cx, window, "settings-gear");
    click(cx, window, "settings-section-keyboard");
    click(cx, window, "shortcut-NewThread-key");
    cx.simulate_keystrokes(window, "cmd-k");
    // The first recording's timer is still alive when the second recording begins.
    cx.executor().advance_clock(Duration::from_millis(600));
    cx.run_until_parked();
    click(cx, window, "settings-section-general");
    click(cx, window, "settings-section-keyboard");
    click(cx, window, "shortcut-NewThread-key");
    cx.simulate_keystrokes(window, "cmd-j");
    cx.executor().advance_clock(Duration::from_millis(500));
    cx.run_until_parked();
    let binding = cx.update(|cx| {
        kg_core::Workspace::global(cx)
            .read(cx)
            .keymap()
            .binding("NewThread")
            .map(str::to_owned)
    });
    assert_eq!(
        binding, None,
        "a stale timer saved the first key of the new chord"
    );
    cx.simulate_keystrokes(window, "cmd-n");
    cx.run_until_parked();
    let binding = cx.update(|cx| {
        kg_core::Workspace::global(cx)
            .read(cx)
            .keymap()
            .binding("NewThread")
            .map(str::to_owned)
    });
    assert_eq!(
        binding.as_deref(),
        Some(format!("{} {}", recorded("cmd-j"), recorded("cmd-n")).as_str())
    );
}

#[gpui_kit::test]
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
    click(cx, window, "settings-gear");
    click(cx, window, "settings-section-keyboard");
    click(cx, window, "keymap-reset-context-select");
    press_key(cx, window, "down");
    press_key(cx, window, "enter");
    cx.run_until_parked();
    click(cx, window, "shortcut-keymap-reset-context-reset");
    cx.run_until_parked();
    let (window_key, prompt_key) = cx.update(|cx| {
        let map = kg_core::Workspace::global(cx).read(cx).keymap().clone();
        (
            map.binding("NewThread").map(str::to_owned),
            map.binding("NewSavedPrompt").map(str::to_owned),
        )
    });
    assert_eq!(window_key, None, "the window context was not reset");
    assert!(prompt_key.is_some(), "another context was reset too");
}

#[gpui_kit::test]
fn an_unreadable_keymap_file_is_reported_where_it_is_fixed(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    std::fs::write(data.path().join("keymap.json"), "{").unwrap();
    cx.update(|cx| kg_core::Workspace::global(cx).update(cx, kg_core::Workspace::reload_keymap));
    click(cx, window, "settings-gear");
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

#[gpui_kit::test]
fn the_context_picker_is_the_same_height_as_the_reset_button(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    click(cx, window, "settings-gear");
    click(cx, window, "settings-section-keyboard");
    let picker = height_of(cx, window, "keymap-reset-context-select");
    let reset = height_of(cx, window, "shortcut-keymap-reset-context-reset");
    assert!(
        (picker - reset).abs() < 0.5,
        "picker {picker} px, reset {reset} px"
    );
    assert!((picker - 24.).abs() < 0.5, "picker {picker} px");
}
