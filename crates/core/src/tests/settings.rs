use gpui_kit::TestAppContext;
use kg_domain::*;
use serde_json::json;

use super::{Fixture, op};
use crate::Workspace;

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
            key: "secondary-j".into(),
            reset: false,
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
    let expected = crate::parse_key("secondary-j")
        .expect("secondary-j parses")
        .unparse(crate::host_os());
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
        // The chat row's Escape is the plain key a window row must not take.
        crate::settings::chord(&chord, shortcut.scope)
            .unwrap_or_else(|error| panic!("{}: {error}", shortcut.name));
    }
}

#[test]
fn every_fixed_window_key_is_refused_as_another_shortcut_s_key() {
    for platform in [KeyPlatform::Mac, KeyPlatform::Windows, KeyPlatform::Linux] {
        for key in FIXED_KEYS {
            assert_eq!(
                crate::settings::keymap_conflict(
                    "NewThread",
                    key.chord,
                    &Keymap::default(),
                    platform
                ),
                Some(key.name.to_owned()),
                "{} is {key:?} on {platform:?}",
                key.chord
            );
        }
    }
}

#[test]
fn an_unreadable_saved_chord_is_judged_as_its_default() {
    let mut overrides = Keymap::default();
    overrides.set("NewThread".into(), "new-thread".into());
    overrides.set("ToggleSidebar".into(), "secondary-n".into());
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
                let expected = left
                    .scope
                    .can_overlap(right.scope)
                    .then(|| left.name.to_owned());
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
    overrides.set("NewThread".into(), "secondary-b".into());
    let found = crate::settings::collisions(&overrides, KeyPlatform::Mac);
    assert_eq!(found, ["cmd-b: NewThread and ToggleSidebar"]);
}

#[test]
fn a_shortcut_on_its_own_fixed_alias_is_not_a_collision() {
    let mut overrides = Keymap::default();
    overrides.set("Bigger".into(), "cmd-+".into());
    assert!(crate::settings::collisions(&overrides, KeyPlatform::Mac).is_empty());
}

#[gpui_kit::test]
async fn keymap_check_accepts_a_shortcut_on_its_own_fixed_alias(cx: &mut TestAppContext) {
    let _fixture = Fixture::seeded(cx, |store| {
        store
            .set_setting("keymap", &json!({ "shared": { "Bigger": "cmd-+" } }))
            .unwrap();
    })
    .await;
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
    assert_eq!(exit_code, 0);
    assert_eq!(stdout, "No collisions.\n");
}

#[test]
fn a_saved_sequence_that_starts_with_another_default_is_a_collision() {
    let mut overrides = Keymap::default();
    overrides.set("NewThread".into(), "secondary-shift-p secondary-x".into());
    let found = crate::settings::collisions(&overrides, KeyPlatform::Mac);
    assert_eq!(found, ["cmd-shift-p: NewThread and OpenCommandList"]);
}

#[test]
fn a_collision_is_judged_on_the_machines_keys() {
    let mut overrides = Keymap::default();
    overrides.set("NewThread".into(), "ctrl-shift-=".into());
    assert!(
        crate::settings::collisions(&overrides, KeyPlatform::Mac).is_empty(),
        "Ctrl+Shift+= is not Bigger on macOS"
    );
    assert_eq!(
        crate::settings::collisions(&overrides, KeyPlatform::Windows),
        ["ctrl-shift-=: Bigger and NewThread"],
        "Ctrl+Shift+= is Bigger on Windows"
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
            key: "secondary-j".into(),
            reset: false,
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
