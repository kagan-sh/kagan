use gpui_kit::TestAppContext;
use kg_domain::*;
use serde_json::json;

use super::{Fixture, op};
use crate::Workspace;

// A chord as the save path keeps it on this machine: `secondary` and `primary` expand first,
// then the key is spelled the way this host does.
fn host_chord(chord: &str) -> String {
    crate::parse_key(&expand_secondary(chord, KeyPlatform::host()))
        .expect("the chord parses")
        .unparse(crate::host_os())
}

// The key these tests save: no default and no fixed key takes it on any of the three machines,
// which `the_test_key_is_free_on_every_platform` checks.
const FREE: &str = "secondary-o";

fn keys(chord: &str, platform: KeyPlatform) -> Vec<String> {
    chord
        .split_whitespace()
        .map(|key| {
            crate::parse_chord(key, platform)
                .expect("a written key parses")
                .unparse(crate::os(platform))
        })
        .collect()
}

#[test]
fn the_test_key_is_free_on_every_platform() {
    for platform in [KeyPlatform::Mac, KeyPlatform::Windows, KeyPlatform::Linux] {
        let entered = keys(FREE, platform);
        for shortcut in SHORTCUTS {
            let Some(chord) =
                default_chord(shortcut.name, platform).filter(|chord| !chord.trim().is_empty())
            else {
                continue;
            };
            assert!(
                !overlaps(&keys(&chord, platform), &entered),
                "{} takes {chord} on {platform:?}",
                shortcut.name
            );
        }
        for fixed in FIXED_KEYS
            .iter()
            .filter(|key| !key.chord(platform).trim().is_empty())
        {
            let chord = fixed.chord(platform);
            assert!(
                !overlaps(&keys(chord, platform), &entered),
                "{} takes {chord} on {platform:?}",
                fixed.name
            );
        }
    }
}

#[gpui_kit::test]
async fn preference_set_stores_a_boolean(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx).await;
    let refused = op(
        Op::Preference(PreferenceOp::Set {
            key: "confirm-archive".into(),
            value: json!("yes"),
        }),
        cx,
    )
    .await
    .unwrap_err();
    assert!(
        matches!(refused, OpError::Invalid(ref message) if message.contains("true or false")),
        "{refused}"
    );
    op(
        Op::Preference(PreferenceOp::Set {
            key: "confirm-archive".into(),
            value: json!(true),
        }),
        cx,
    )
    .await
    .unwrap();
    let OpResult::Setting(value) = op(
        Op::Preference(PreferenceOp::Get {
            key: "confirm-archive".into(),
        }),
        cx,
    )
    .await
    .unwrap() else {
        panic!("preference")
    };
    assert_eq!(value, json!(true));
}

#[gpui_kit::test]
async fn the_preference_keys_named_in_help_are_accepted(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx).await;
    for key in [
        "confirm-archive",
        "agent-integration",
        "notify",
        "plugin-status",
        "terminal-font-size",
        "branch-prefix",
        "terminal-copy-on-select",
        "terminal-links-browser",
        "density",
        "main.left-sidebar",
        "main.right-sidebar",
        "main.left-width",
        "main.right-width",
        "main.review-wrap",
    ] {
        let result = op(Op::Preference(PreferenceOp::Get { key: key.into() }), cx).await;
        assert!(result.is_ok(), "help names {key}, which is refused");
    }
}

#[gpui_kit::test]
async fn plugin_status_is_a_boolean(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx).await;
    let refused = op(
        Op::Preference(PreferenceOp::Set {
            key: "plugin-status".into(),
            value: json!("yes"),
        }),
        cx,
    )
    .await
    .unwrap_err();
    assert!(
        matches!(refused, OpError::Invalid(ref message) if message.contains("true or false")),
        "{refused}"
    );
    op(
        Op::Preference(PreferenceOp::Set {
            key: "plugin-status".into(),
            value: json!(false),
        }),
        cx,
    )
    .await
    .unwrap();
    let OpResult::Setting(value) = op(
        Op::Preference(PreferenceOp::Get {
            key: "plugin-status".into(),
        }),
        cx,
    )
    .await
    .unwrap() else {
        panic!("preference")
    };
    assert_eq!(value, json!(false));
}

#[gpui_kit::test]
async fn terminal_font_size_accepts_only_whole_points_in_range(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx).await;
    for value in [json!(8), json!(25), json!(12.5), json!("12")] {
        let result = op(
            Op::Preference(PreferenceOp::Set {
                key: "terminal-font-size".into(),
                value: value.clone(),
            }),
            cx,
        )
        .await;
        assert!(
            matches!(result, Err(OpError::Invalid(_))),
            "accepted {value}"
        );
    }
    for value in [9, 24] {
        op(
            Op::Preference(PreferenceOp::Set {
                key: "terminal-font-size".into(),
                value: json!(value),
            }),
            cx,
        )
        .await
        .unwrap();
    }
}

#[gpui_kit::test]
async fn a_theme_set_after_the_migration_stays(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx).await;
    op(
        Op::Theme(ThemeOp::Set {
            theme: "ember".into(),
            mode: Appearance::Dark,
        }),
        cx,
    )
    .await
    .unwrap();
    let OpResult::Theme(settings) = op(Op::Theme(ThemeOp::Get), cx).await.unwrap() else {
        panic!("theme")
    };
    assert_eq!(settings.theme, "ember");
}

#[gpui_kit::test]
async fn a_saved_fjord_choice_survives_a_restart(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    op(
        Op::Theme(ThemeOp::Set {
            theme: "fjord".into(),
            mode: Appearance::Dark,
        }),
        cx,
    )
    .await
    .unwrap();
    let _fixture = fixture.restart(cx, |_| {}).await;
    let OpResult::Theme(settings) = op(Op::Theme(ThemeOp::Get), cx).await.unwrap() else {
        panic!("theme")
    };
    assert_eq!(
        settings,
        ThemeSettings {
            theme: "fjord".into(),
            mode: Appearance::Dark,
        }
    );
}

#[gpui_kit::test]
async fn a_shortcut_is_saved_in_the_keymap_file(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    op(
        Op::Keymap(KeymapOp::Set {
            action: "NewThread".into(),
            key: FREE.into(),
            reset: false,
            replace: false,
        }),
        cx,
    )
    .await
    .unwrap();
    let path = fixture.dir.path().join("keymap.json");
    let text = std::fs::read_to_string(&path).expect("the keymap file is written");
    let saved: Keymap = serde_json::from_str(&text).expect("the keymap file is JSON");
    assert_eq!(saved.version, KEYMAP_VERSION);
    assert_eq!(saved.binding("NewThread"), Some(host_chord(FREE).as_str()));
}

#[gpui_kit::test]
async fn the_example_keymap_in_the_book_imports(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let example =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../book/src/keymap.example.json");
    op(
        Op::Keymap(KeymapOp::Import {
            file: Some(example),
            force: false,
        }),
        cx,
    )
    .await
    .expect("the book's example keymap imports");
    let binding = cx.update(|cx| {
        Workspace::global(cx)
            .read(cx)
            .keymap()
            .binding("NextHunk")
            .map(str::to_owned)
    });
    assert_eq!(binding.as_deref(), Some("] c"));
    assert!(fixture.dir.path().join("keymap.json").exists());
}

#[gpui_kit::test]
async fn the_old_settings_map_migrates_to_the_file_once(cx: &mut TestAppContext) {
    let fixture = Fixture::seeded(cx, |store| {
        store
            .set_setting(
                "keymap",
                &json!({ "shared": { "NewThread": "secondary-j" } }),
            )
            .unwrap();
    })
    .await;
    let path = fixture.dir.path().join("keymap.json");
    let saved: Keymap =
        serde_json::from_str(&std::fs::read_to_string(&path).expect("migrated")).unwrap();
    assert_eq!(saved.binding("NewThread"), Some("secondary-j"));
    let binding = cx.update(|cx| {
        Workspace::global(cx)
            .read(cx)
            .keymap()
            .binding("NewThread")
            .map(str::to_owned)
    });
    assert_eq!(binding.as_deref(), Some("secondary-j"));
}

#[gpui_kit::test]
async fn a_migrated_new_thread_key_keeps_its_own_context(cx: &mut TestAppContext) {
    let fixture = Fixture::seeded(cx, |store| {
        store
            .set_setting(
                "keymap",
                &json!({ "shared": { "UseProjectFolder": "secondary-alt-j" } }),
            )
            .unwrap();
    })
    .await;
    let path = fixture.dir.path().join("keymap.json");
    let saved: Keymap =
        serde_json::from_str(&std::fs::read_to_string(&path).expect("migrated")).unwrap();
    assert_eq!(
        saved.context_of("UseProjectFolder"),
        Some(KeyContext::Start)
    );
    let copy = fixture.dir.path().join("export.json");
    op(
        Op::Keymap(KeymapOp::Export {
            path: Some(copy.clone()),
        }),
        cx,
    )
    .await
    .unwrap();
    op(
        Op::Keymap(KeymapOp::Import {
            file: Some(copy),
            force: false,
        }),
        cx,
    )
    .await
    .expect("the migrated file imports");
}

#[gpui_kit::test]
async fn deleting_the_keymap_file_does_not_bring_back_the_settings_row(cx: &mut TestAppContext) {
    let fixture = Fixture::seeded(cx, |store| {
        store
            .set_setting(
                "keymap",
                &json!({ "shared": { "NewThread": "secondary-j" } }),
            )
            .unwrap();
    })
    .await;
    let path = fixture.dir.path().join("keymap.json");
    let _fixture = fixture
        .restart(cx, move |_| {
            std::fs::remove_file(&path).unwrap();
        })
        .await;
    let binding = cx.update(|cx| {
        Workspace::global(cx)
            .read(cx)
            .keymap()
            .binding("NewThread")
            .map(str::to_owned)
    });
    assert_eq!(binding, None, "the old settings row came back");
}

#[gpui_kit::test]
async fn a_keymap_file_kagan_cannot_read_does_not_stop_the_app(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("keymap.json"),
        "{\"version\":1,\"bindings\":{",
    )
    .unwrap();
    let store = kg_store::Store::open(dir.path().join("kagan.sqlite3")).unwrap();
    store
        .put_project(&Project {
            id: ProjectId("project".into()),
            kind: ProjectKind::Standard,
            name: "Project".into(),
            path: dunce::canonicalize(dir.path()).unwrap(),
            git_remote_url: None,
            sort: 0,
            program: None,
        })
        .unwrap();
    drop(store);
    let workspace = super::open_at(&dir, cx, |_| {}).await.unwrap();
    cx.update(|cx| {
        let workspace = workspace.read(cx);
        assert_eq!(workspace.keymap().binding("NewThread"), None);
        assert!(
            workspace.keymap_error().is_some(),
            "the read error is kept for Settings"
        );
    });
}

#[gpui_kit::test]
async fn a_fixed_system_key_cannot_be_taken_with_replace(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx).await;
    let quit = FIXED_KEYS
        .iter()
        .find(|key| key.name == "Quit kagan")
        .expect("Quit is a fixed key");
    let error = op(
        Op::Keymap(KeymapOp::Set {
            action: "NewThread".into(),
            key: quit.chord(KeyPlatform::host()).into(),
            reset: false,
            replace: true,
        }),
        cx,
    )
    .await
    .unwrap_err();
    assert!(
        matches!(error, OpError::Invalid(ref message) if message.contains("fixed system key")),
        "{error}"
    );
}

#[gpui_kit::test]
async fn a_saved_binding_cannot_hide_the_fixed_key_it_masks(cx: &mut TestAppContext) {
    let quit = FIXED_KEYS
        .iter()
        .find(|key| key.name == "Quit kagan")
        .expect("Quit is a fixed key");
    let chord = quit.chord(KeyPlatform::host()).to_owned();
    let seeded = chord.clone();
    let _fixture = Fixture::seeded(cx, move |store| {
        store
            .set_setting(
                "keymap",
                &json!({
                    "version": 1,
                    "bindings": { "window": { "OpenCommandList": seeded } }
                }),
            )
            .unwrap();
    })
    .await;
    let error = op(
        Op::Keymap(KeymapOp::Set {
            action: "ToggleSidebar".into(),
            key: chord,
            reset: false,
            replace: true,
        }),
        cx,
    )
    .await
    .unwrap_err();
    assert!(
        matches!(error, OpError::Invalid(ref message) if message.contains("fixed system key")),
        "{error}"
    );
    let saved = cx.update(|cx| {
        Workspace::global(cx)
            .read(cx)
            .keymap()
            .binding("ToggleSidebar")
            .map(str::to_owned)
    });
    assert_eq!(saved, None, "the fixed key was written anyway");
}

#[test]
fn a_saved_chord_a_fixed_key_owns_is_named() {
    assert_eq!(
        crate::settings::fixed_owner("cmd-q", KeyPlatform::Mac).as_deref(),
        Some("Quit kagan")
    );
    assert_eq!(
        crate::settings::fixed_owner("ctrl-shift-q", KeyPlatform::Linux).as_deref(),
        Some("Quit kagan")
    );
    assert_eq!(
        crate::settings::fixed_owner("cmd-q cmd-n", KeyPlatform::Mac).as_deref(),
        Some("Quit kagan"),
        "a fixed key is the first key of the chord"
    );
    assert_eq!(crate::settings::fixed_owner("f10", KeyPlatform::Mac), None);
}

#[gpui_kit::test]
async fn a_saved_prompt_key_cannot_take_a_fixed_key(cx: &mut TestAppContext) {
    let fixture = Fixture::seeded(cx, |store| {
        store
            .set_setting(
                "keymap",
                &json!({
                    "version": 1,
                    "bindings": { "saved-prompts": { "NewSavedPrompt": "cmd-q" } }
                }),
            )
            .unwrap();
    })
    .await;
    let quit = FIXED_KEYS
        .iter()
        .find(|key| key.name == "Quit kagan")
        .expect("Quit is a fixed key");
    let chord = quit.chord(KeyPlatform::host()).to_owned();

    let refused = op(
        Op::Keymap(KeymapOp::Set {
            action: "NewSavedPrompt".into(),
            key: chord.clone(),
            reset: false,
            replace: false,
        }),
        cx,
    )
    .await
    .unwrap_err();
    assert!(
        matches!(refused, OpError::Conflict(ref owner) if owner == "Quit kagan"),
        "{refused}"
    );

    let file = fixture.dir.path().join("import.json");
    std::fs::write(
        &file,
        json!({
            "version": 1,
            "bindings": { "saved-prompts": { "NewSavedPrompt": chord } }
        })
        .to_string(),
    )
    .unwrap();
    let refused = op(
        Op::Keymap(KeymapOp::Import {
            file: Some(file),
            force: true,
        }),
        cx,
    )
    .await
    .unwrap_err();
    assert!(
        matches!(refused, OpError::Conflict(ref owner) if owner == "Quit kagan"),
        "{refused}"
    );

    let OpResult::Cli {
        exit_code, stdout, ..
    } = op(
        Op::Keymap(KeymapOp::Check {
            platform: Some(KeyPlatform::Mac),
        }),
        cx,
    )
    .await
    .unwrap()
    else {
        panic!("check")
    };
    assert_eq!(exit_code, 1);
    assert!(stdout.contains("NewSavedPrompt and Quit kagan"), "{stdout}");
}

#[test]
fn a_keymap_file_over_64_kib_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("keymap.json");
    std::fs::write(&path, " ".repeat(64 * 1024 + 1)).unwrap();
    let refused = crate::settings::read_keymap_file(&path).unwrap_err();
    assert!(
        refused.to_string().contains("larger than 64 KiB"),
        "{refused}"
    );
}

#[test]
fn a_key_in_another_context_is_not_a_collision() {
    let overrides = Keymap::default();
    assert_eq!(
        crate::settings::keymap_conflict("NextHunk", "secondary-b", &overrides, KeyPlatform::Mac),
        None,
        "a review key may take a window key"
    );
    assert_eq!(
        crate::settings::keymap_conflict(
            "ToggleSidebar",
            "secondary-n",
            &overrides,
            KeyPlatform::Mac
        ),
        Some("NewThread".into()),
        "two window keys cannot take one key"
    );
}

#[gpui_kit::test]
async fn a_built_in_takes_a_two_key_chord(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    op(
        Op::Keymap(KeymapOp::Set {
            action: "NewThread".into(),
            key: "secondary-k secondary-n".into(),
            reset: false,
            replace: false,
        }),
        cx,
    )
    .await
    .unwrap();
    let saved = cx.update(|cx| {
        Workspace::global(cx)
            .read(cx)
            .keymap()
            .binding("NewThread")
            .map(str::to_owned)
    });
    assert_eq!(
        saved.as_deref().map(|key| key.split_whitespace().count()),
        Some(2)
    );
    assert!(fixture.dir.path().join("keymap.json").exists());
}

#[gpui_kit::test]
async fn import_replaces_every_override_and_reset_drops_a_context(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    op(
        Op::Keymap(KeymapOp::Set {
            action: "NewThread".into(),
            key: "f10".into(),
            reset: false,
            replace: false,
        }),
        cx,
    )
    .await
    .unwrap();
    op(
        Op::Keymap(KeymapOp::Set {
            action: "NextHunk".into(),
            key: "f9".into(),
            reset: false,
            replace: false,
        }),
        cx,
    )
    .await
    .unwrap();
    let copy = fixture.dir.path().join("export.json");
    op(
        Op::Keymap(KeymapOp::Export {
            path: Some(copy.clone()),
        }),
        cx,
    )
    .await
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(&copy).unwrap(),
        std::fs::read_to_string(fixture.dir.path().join("keymap.json")).unwrap()
    );
    let imported = json!({
        "version": 1,
        "bindings": { "window": { "ToggleSidebar": "f10" } }
    });
    let path = fixture.dir.path().join("import.json");
    std::fs::write(&path, serde_json::to_string_pretty(&imported).unwrap()).unwrap();
    let OpResult::Warnings(diff) = op(
        Op::Keymap(KeymapOp::Import {
            file: Some(path.clone()),
            force: false,
        }),
        cx,
    )
    .await
    .unwrap() else {
        panic!("import");
    };
    assert_eq!(
        diff,
        [
            "NewThread: f10 -> not set",
            "NextHunk: f9 -> not set",
            "ToggleSidebar: not set -> f10"
        ]
    );
    let OpResult::Setting(_) = op(
        Op::Keymap(KeymapOp::Set {
            action: "NextHunk".into(),
            key: "f9".into(),
            reset: false,
            replace: false,
        }),
        cx,
    )
    .await
    .unwrap() else {
        panic!("set");
    };
    op(
        Op::Keymap(KeymapOp::Reset {
            context: Some(KeyContext::Review),
        }),
        cx,
    )
    .await
    .unwrap();
    let binding = cx.update(|cx| {
        let map = Workspace::global(cx).read(cx).keymap().clone();
        (
            map.binding("ToggleSidebar").map(str::to_owned),
            map.binding("NextHunk").map(str::to_owned),
        )
    });
    assert_eq!(binding.0, Some("f10".into()));
    assert_eq!(binding.1, None);
}

#[gpui_kit::test]
async fn import_refuses_a_collision_unless_forced(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let path = fixture.dir.path().join("clash.json");
    let clashing = json!({
        "version": 1,
        "bindings": { "window": { "NewThread": "secondary-b" } }
    });
    std::fs::write(&path, serde_json::to_string_pretty(&clashing).unwrap()).unwrap();
    let refused = op(
        Op::Keymap(KeymapOp::Import {
            file: Some(path.clone()),
            force: false,
        }),
        cx,
    )
    .await
    .unwrap_err();
    assert!(
        matches!(refused, OpError::Conflict(ref line)
            if line.starts_with(&format!("{}:", host_chord("secondary-b")))),
        "{refused}"
    );
    op(
        Op::Keymap(KeymapOp::Import {
            file: Some(path),
            force: true,
        }),
        cx,
    )
    .await
    .unwrap();
    let binding = cx.update(|cx| {
        Workspace::global(cx)
            .read(cx)
            .keymap()
            .binding("NewThread")
            .map(str::to_owned)
    });
    assert_eq!(binding.as_deref(), Some("secondary-b"));
}

#[gpui_kit::test]
async fn the_keymap_file_reloads_without_a_restart(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let path = fixture.dir.path().join("keymap.json");
    let edited = json!({ "version": 1, "bindings": { "window": { "NewThread": "f11" } } });
    std::fs::write(&path, serde_json::to_string_pretty(&edited).unwrap()).unwrap();
    fixture.workspace.update(cx, Workspace::reload_keymap);
    let binding = cx.update(|cx| {
        Workspace::global(cx)
            .read(cx)
            .keymap()
            .binding("NewThread")
            .map(str::to_owned)
    });
    assert_eq!(binding.as_deref(), Some("f11"));
}

#[gpui_kit::test]
async fn a_saved_shortcut_is_kept_and_announced(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let announced = std::rc::Rc::new(std::cell::Cell::new(false));
    let workspace = fixture.workspace.clone();
    let _subscription = cx.update({
        let announced = announced.clone();
        move |cx| {
            cx.subscribe(&workspace, move |_, event: &crate::WorkspaceEvent, _| {
                if matches!(event, crate::WorkspaceEvent::Changed) {
                    announced.set(true);
                }
            })
        }
    });
    op(
        Op::Keymap(kg_domain::KeymapOp::Set {
            action: "NewThread".into(),
            key: FREE.into(),
            reset: false,
            replace: false,
        }),
        cx,
    )
    .await
    .unwrap();
    cx.run_until_parked();
    assert!(
        announced.get(),
        "the window was not told of the saved shortcut"
    );
    let saved = cx.update(|cx| {
        Workspace::global(cx)
            .read(cx)
            .keymap()
            .binding("NewThread")
            .map(str::to_owned)
    });
    let expected = host_chord(FREE);
    assert_eq!(saved.as_deref(), Some(expected.as_str()));
}

#[gpui_kit::test]
async fn shortcut_keys_are_checked_before_they_are_saved(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx).await;
    for key in ["$(rm)", "cmd-🚀", "f01", "f+1", "f0", "f36", "cmd-f1x"] {
        let result = op(
            Op::Keymap(kg_domain::KeymapOp::Set {
                action: "NewThread".into(),
                key: key.into(),
                reset: false,
                replace: false,
            }),
            cx,
        )
        .await;
        assert!(result.is_err(), "accepted {key}");
    }
    for key in [
        "secondary-alt-n",
        "cmd-shift-k",
        "cmd-,",
        "f1",
        "f35",
        "cmd-ä",
    ] {
        let result = op(
            Op::Keymap(kg_domain::KeymapOp::Set {
                action: "NewThread".into(),
                key: key.into(),
                reset: false,
                replace: false,
            }),
            cx,
        )
        .await;
        assert!(
            matches!(result, Ok(_) | Err(OpError::Conflict(_))),
            "refused {key}"
        );
    }
}

#[gpui_kit::test]
async fn a_plain_key_or_a_bare_ctrl_is_refused_by_the_command_line_too(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx).await;
    for key in ["j", "ctrl-j", "a"] {
        let error = op(
            Op::Keymap(KeymapOp::Set {
                action: "ToggleSidebar".into(),
                key: key.into(),
                reset: false,
                replace: false,
            }),
            cx,
        )
        .await
        .unwrap_err();
        assert!(
            matches!(error, OpError::Invalid(ref message) if message == crate::settings::keys::PROGRAM_KEY),
            "{key} was not refused as a program key: {error}"
        );
    }
    let saved = cx.update(|cx| {
        Workspace::global(cx)
            .read(cx)
            .keymap()
            .binding("ToggleSidebar")
            .map(str::to_owned)
    });
    assert_eq!(saved, None, "a refused key was saved");
}

#[test]
fn every_default_shortcut_is_a_key_the_save_path_accepts() {
    for shortcut in SHORTCUTS {
        let Some(chord) = default_chord(shortcut.name, KeyPlatform::host()) else {
            continue;
        };
        if chord.is_empty() {
            continue;
        }
        // The chat row's Escape is the plain key a window row must not take. A prefixed default
        // is a sequence, so each key is judged in turn.
        for (at, key) in chord.split_whitespace().enumerate() {
            crate::settings::chord_at(key, at == 0, shortcut.scope.context())
                .unwrap_or_else(|error| panic!("{}: {error}", shortcut.name));
        }
    }
}

#[test]
fn every_fixed_window_key_is_refused_as_another_shortcut_s_key() {
    for platform in [KeyPlatform::Mac, KeyPlatform::Windows, KeyPlatform::Linux] {
        for key in FIXED_KEYS {
            let chord = key.chord(platform);
            if chord.is_empty() {
                continue;
            }
            assert_eq!(
                crate::settings::keymap_conflict("NewThread", chord, &Keymap::default(), platform),
                Some(key.name.to_owned()),
                "{chord} is {key:?} on {platform:?}"
            );
        }
    }
}

#[test]
fn an_unreadable_saved_chord_is_judged_as_its_default() {
    let mut overrides = Keymap::default();
    overrides.set("NewThread".into(), KeyContext::Window, "new-thread".into());
    overrides.set(
        "ToggleSidebar".into(),
        KeyContext::Window,
        "secondary-n".into(),
    );
    assert_eq!(
        crate::settings::collisions(&overrides, KeyPlatform::Mac),
        ["cmd-n: NewThread and ToggleSidebar"]
    );
}

#[gpui_kit::test]
async fn keymap_check_finds_no_collision_in_the_shipped_table(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx).await;
    let OpResult::Cli {
        exit_code,
        stdout,
        stderr,
    } = op(Op::Keymap(KeymapOp::Check { platform: None }), cx)
        .await
        .unwrap()
    else {
        panic!("check")
    };
    assert_eq!(exit_code, 0);
    assert_eq!(stdout, "No collisions.\n");
    assert_eq!(stderr, "");
}

#[gpui_kit::test]
async fn keymap_check_reports_a_stored_collision(cx: &mut TestAppContext) {
    let _fixture = Fixture::seeded(cx, |store| {
        store
            .set_setting(
                "keymap",
                &json!({ "shared": { "NewThread": "secondary-b" } }),
            )
            .unwrap();
    })
    .await;
    let OpResult::Cli {
        exit_code,
        stdout,
        stderr,
    } = op(
        Op::Keymap(KeymapOp::Check {
            platform: Some(KeyPlatform::Mac),
        }),
        cx,
    )
    .await
    .unwrap()
    else {
        panic!("check")
    };
    assert_eq!(exit_code, 1);
    assert_eq!(stdout, "cmd-b: NewThread and ToggleSidebar\n");
    assert_eq!(stderr, "");
}

#[test]
fn the_checker_judges_a_shared_chord_by_the_context_it_binds_in() {
    for platform in [KeyPlatform::Mac, KeyPlatform::Windows, KeyPlatform::Linux] {
        for left in SHORTCUTS {
            let Some(chord) = default_chord(left.name, platform) else {
                continue;
            };
            if chord.is_empty() {
                continue;
            }
            for right in SHORTCUTS {
                if right.name == left.name
                    || default_chord(right.name, platform).as_deref() != Some(chord.as_str())
                {
                    continue;
                }
                let expected =
                    (left.scope.context() == right.scope.context()).then(|| left.name.to_owned());
                assert_eq!(
                    crate::settings::keymap_conflict(
                        right.name,
                        &chord,
                        &Keymap::default(),
                        platform
                    ),
                    expected,
                    "{} vs {} on {platform:?}",
                    left.name,
                    right.name
                );
            }
        }
    }
}

#[test]
fn a_chat_key_and_a_review_key_may_share_one_chord() {
    let overrides = Keymap::default();
    for action in ["SendChat", "SendReview"] {
        assert_eq!(
            crate::settings::keymap_conflict(
                action,
                "secondary-enter",
                &overrides,
                KeyPlatform::Mac
            ),
            None,
            "{action}"
        );
    }
    assert!(crate::settings::collisions(&overrides, KeyPlatform::Mac).is_empty());
}

#[test]
fn a_saved_chord_that_takes_another_default_is_a_collision() {
    let mut overrides = Keymap::default();
    overrides.set("NewThread".into(), KeyContext::Window, "secondary-b".into());
    let found = crate::settings::collisions(&overrides, KeyPlatform::Mac);
    assert_eq!(found, ["cmd-b: NewThread and ToggleSidebar"]);
    assert_eq!(
        crate::settings::collisions(&overrides, KeyPlatform::Linux),
        ["ctrl-shift-b: NewThread and ToggleSidebar"],
        "secondary-b is Ctrl+Shift+B off macOS, where ToggleSidebar also is"
    );
}

#[test]
fn a_saved_sequence_that_starts_with_another_default_is_a_collision() {
    let mut overrides = Keymap::default();
    overrides.set(
        "NewThread".into(),
        KeyContext::Window,
        "secondary-shift-p secondary-x".into(),
    );
    let found = crate::settings::collisions(&overrides, KeyPlatform::Mac);
    assert_eq!(found, ["cmd-shift-p: NewThread and OpenCommandList"]);
}

#[test]
fn a_collision_is_judged_on_the_machines_keys() {
    let mut overrides = Keymap::default();
    overrides.set(
        "NewThread".into(),
        KeyContext::Window,
        "ctrl-shift-up".into(),
    );
    assert!(
        crate::settings::collisions(&overrides, KeyPlatform::Mac).is_empty(),
        "Ctrl+Shift+Up is not Bigger on macOS"
    );
    assert_eq!(
        crate::settings::collisions(&overrides, KeyPlatform::Windows),
        ["ctrl-shift-up: Bigger and NewThread"],
        "Ctrl+Shift+Up is Bigger on Windows"
    );
}

#[gpui_kit::test]
async fn notify_is_all_asks_or_off(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx).await;
    for refused in [json!(true), json!(false), json!("yes")] {
        let error = op(
            Op::Preference(PreferenceOp::Set {
                key: "notify".into(),
                value: refused,
            }),
            cx,
        )
        .await
        .unwrap_err();
        assert!(
            matches!(error, OpError::Invalid(ref message) if message.contains("all, asks or off")),
            "{error}"
        );
    }
    for level in ["all", "asks", "off"] {
        op(
            Op::Preference(PreferenceOp::Set {
                key: "notify".into(),
                value: json!(level),
            }),
            cx,
        )
        .await
        .unwrap();
    }
}

#[gpui_kit::test]
async fn branch_prefix_must_start_a_git_branch(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx).await;
    for good in ["", "feat/", "feat-", "a-b/c-"] {
        op(
            Op::Preference(PreferenceOp::Set {
                key: "branch-prefix".into(),
                value: json!(good),
            }),
            cx,
        )
        .await
        .unwrap_or_else(|error| panic!("{good:?} is refused: {error}"));
    }
    for bad in [
        "team",
        "feat_",
        "refs/x/",
        "bad space/",
        "-flag",
        "a..b",
        "x~",
        "a/b.lock/",
        &"x".repeat(41),
    ] {
        let refused = op(
            Op::Preference(PreferenceOp::Set {
                key: "branch-prefix".into(),
                value: json!(bad),
            }),
            cx,
        )
        .await
        .unwrap_err();
        assert!(
            matches!(refused, OpError::Invalid(_)),
            "{bad:?} gave {refused}"
        );
        assert!(
            refused
                .to_string()
                .contains(kg_domain::prefs::BRANCH_PREFIX_RULE),
            "{bad:?} gave {refused}"
        );
    }
    let OpResult::Setting(value) = op(
        Op::Preference(PreferenceOp::Get {
            key: "branch-prefix".into(),
        }),
        cx,
    )
    .await
    .unwrap() else {
        panic!("preference")
    };
    assert_eq!(value, json!("a-b/c-"));
}

#[gpui_kit::test]
async fn a_built_in_shortcut_can_lose_its_key_and_reset_brings_it_back(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx).await;
    op(
        Op::Keymap(KeymapOp::Remove {
            action: "NewThread".into(),
        }),
        cx,
    )
    .await
    .unwrap();
    cx.run_until_parked();
    let unbound = cx.update(|cx| {
        Workspace::global(cx)
            .read(cx)
            .keymap()
            .binding("NewThread")
            .map(str::to_owned)
    });
    assert_eq!(unbound.as_deref(), Some(""));
    op(
        Op::Keymap(KeymapOp::Set {
            action: "NewThread".into(),
            key: FREE.into(),
            reset: false,
            replace: false,
        }),
        cx,
    )
    .await
    .unwrap();
    op(
        Op::Keymap(KeymapOp::Set {
            action: "NewThread".into(),
            key: String::new(),
            reset: true,
            replace: false,
        }),
        cx,
    )
    .await
    .unwrap();
    cx.run_until_parked();
    let reset = cx.update(|cx| {
        Workspace::global(cx)
            .read(cx)
            .keymap()
            .binding("NewThread")
            .map(str::to_owned)
    });
    assert_eq!(reset, None);
}

#[gpui_kit::test]
async fn font_names_are_family_names_or_empty(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx).await;
    for good in ["", "Helvetica Neue", "JetBrains Mono"] {
        op(
            Op::Preference(PreferenceOp::Set {
                key: "font-ui".into(),
                value: json!(good),
            }),
            cx,
        )
        .await
        .unwrap_or_else(|error| panic!("{good:?} is refused: {error}"));
    }
    for bad in ["bad\tname", &"x".repeat(81)] {
        let refused = op(
            Op::Preference(PreferenceOp::Set {
                key: "font-terminal".into(),
                value: json!(bad),
            }),
            cx,
        )
        .await
        .unwrap_err();
        assert!(
            matches!(refused, OpError::Invalid(_)),
            "{bad:?} gave {refused}"
        );
    }
}
