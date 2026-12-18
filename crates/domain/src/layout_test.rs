use super::{LayoutDensity, LayoutPreset, LayoutPresetError, MAX_LAYOUT_BYTES};
use crate::{PluginId, Slot, SlotChoice, prefs};

#[test]
fn an_empty_object_keeps_the_built_in_layout() {
    let preset = LayoutPreset::parse(b"{}").unwrap();
    assert_eq!(preset, LayoutPreset::default());
    assert!(preset.sidebar.default_open);
    assert_eq!(preset.sidebar.width, 256.);
    assert!(!preset.sidebar.compact_rows);
    assert!(!preset.drawer.default_open);
    assert_eq!(preset.drawer.width, 280.);
    assert!(preset.activity_strip.visible);
    assert!(preset.activity_strip.plugin_status);
    assert_eq!(preset.density, LayoutDensity::Comfortable);
    assert_eq!(preset.density.preference(), "default");
    for slot in Slot::ALL {
        assert_eq!(preset.slot_choice(slot, |_| true), SlotChoice::Kagan);
    }
}

#[test]
fn named_fields_parse_with_their_defaults_and_values() {
    let preset = LayoutPreset::parse(
        br#"{
            "name": "Focus",
            "sidebar": { "defaultOpen": false, "width": 300, "compactRows": true },
            "drawer": { "defaultOpen": true, "width": 420 },
            "activityStrip": { "visible": false, "pluginStatus": false },
            "density": "spacious",
            "slots": {
                "threads": "dev.example.list",
                "review": "kagan",
                "chat": "dev.example.chat"
            }
        }"#,
    )
    .unwrap();
    assert_eq!(preset.display_name("focus"), "Focus");
    assert!(!preset.sidebar.default_open);
    assert_eq!(preset.sidebar.width, 300.);
    assert!(preset.sidebar.compact_rows);
    assert!(preset.drawer.default_open);
    assert_eq!(preset.drawer.width, 420.);
    assert!(!preset.activity_strip.visible);
    assert!(!preset.activity_strip.plugin_status);
    assert_eq!(preset.density, LayoutDensity::Spacious);
    assert_eq!(preset.density.preference(), "roomy");
    assert_eq!(
        preset.slots.threads,
        Some(SlotChoice::Plugin(PluginId("dev.example.list".into())))
    );
    assert_eq!(preset.slots.review, Some(SlotChoice::Kagan));
    assert_eq!(
        preset.slots.chat,
        Some(SlotChoice::Plugin(PluginId("dev.example.chat".into())))
    );
}

#[test]
fn widths_clamp_to_the_safe_ranges() {
    let narrow =
        LayoutPreset::parse(br#"{ "sidebar": { "width": 1 }, "drawer": { "width": 1 } }"#).unwrap();
    assert_eq!(narrow.sidebar.width, prefs::LEFT_WIDTH_RANGE.0);
    assert_eq!(narrow.drawer.width, prefs::RIGHT_WIDTH_RANGE.0);
    let huge =
        LayoutPreset::parse(br#"{ "sidebar": { "width": 99999 }, "drawer": { "width": 99999 } }"#)
            .unwrap();
    assert_eq!(huge.sidebar.width, prefs::LEFT_WIDTH_RANGE.1);
    assert_eq!(huge.drawer.width, prefs::RIGHT_WIDTH_RANGE.1);
    let inside =
        LayoutPreset::parse(br#"{ "sidebar": { "width": 320 }, "drawer": { "width": 500 } }"#)
            .unwrap();
    assert_eq!(inside.sidebar.width, 320.);
    assert_eq!(inside.drawer.width, 500.);
}

#[test]
fn unknown_fields_are_rejected_everywhere() {
    for source in [
        r#"{"unknown": true}"#,
        r#"{"sidebar": {"unknown": true}}"#,
        r#"{"drawer": {"width": 300, "extra": 1}}"#,
        r#"{"activityStrip": {"extra": true}}"#,
        r#"{"slots": {"other": "kagan"}}"#,
    ] {
        let error = LayoutPreset::parse(source.as_bytes()).unwrap_err();
        assert!(
            matches!(error, LayoutPresetError::Json(_)),
            "{source}: {error}"
        );
    }
}

#[test]
fn an_unknown_density_or_slot_choice_is_rejected() {
    assert!(LayoutPreset::parse(br#"{"density": "roomy"}"#).is_err());
    assert!(LayoutPreset::parse(br#"{"slots": {"threads": "Not A Plugin"}}"#).is_err());
}

#[test]
fn missing_slot_plugins_fall_back_to_the_built_in() {
    let preset = LayoutPreset::parse(
        br#"{
            "slots": {
                "threads": "dev.example.missing",
                "review": "dev.example.review"
            }
        }"#,
    )
    .unwrap();
    assert_eq!(
        preset.slot_choice(Slot::Threads, |_| false),
        SlotChoice::Kagan
    );
    assert_eq!(
        preset.slot_choice(Slot::Threads, |id| id.0 == "dev.example.missing"),
        SlotChoice::Plugin(PluginId("dev.example.missing".into()))
    );
    assert_eq!(
        preset.slot_choice(Slot::Review, |id| id.0 == "dev.example.review"),
        SlotChoice::Plugin(PluginId("dev.example.review".into()))
    );
    assert_eq!(
        preset.slot_choice(Slot::Review, |id| id.0 == "dev.example.missing"),
        SlotChoice::Kagan,
        "a different plugin cannot fill the review slot"
    );
    assert_eq!(
        preset.slot_choice(Slot::Chat, |_| true),
        SlotChoice::Kagan,
        "a missing chat slot falls back to the built-in"
    );
    let display = LayoutPreset::parse(br#"{"name": "  "}"#).unwrap();
    assert_eq!(display.display_name("quiet"), "quiet");
}

#[test]
fn reading_a_layout_preset_file_parses_its_json() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("focus.json");
    std::fs::write(&path, br#"{"name": "Focus", "density": "compact"}"#).unwrap();
    let preset = LayoutPreset::read(&path).unwrap();
    assert_eq!(preset.display_name("focus"), "Focus");
    assert_eq!(preset.density, LayoutDensity::Compact);
}

#[test]
fn reading_a_layout_preset_rejects_a_directory() {
    let dir = tempfile::tempdir().unwrap();
    assert!(matches!(
        LayoutPreset::read(dir.path()),
        Err(LayoutPresetError::NotAFile)
    ));
}

#[test]
fn reading_a_layout_preset_rejects_an_oversized_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("big.json");
    std::fs::write(
        &path,
        vec![b' '; usize::try_from(MAX_LAYOUT_BYTES).unwrap() + 1],
    )
    .unwrap();
    assert!(matches!(
        LayoutPreset::read(&path),
        Err(LayoutPresetError::TooBig)
    ));
}
