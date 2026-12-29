use crate::tests::test_support::TestAppContext;
use crate::tests::test_support::kg_test;
use kg_domain::*;
use serde_json::json;

use super::{Fixture, op};

async fn boolean_preference(key: &str, accepted: serde_json::Value, cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx).await;
    let refused = op(
        Op::Preference(PreferenceOp::Set {
            key: key.into(),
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
            key: key.into(),
            value: accepted.clone(),
        }),
        cx,
    )
    .await
    .unwrap();
    let OpResult::Setting(value) = op(Op::Preference(PreferenceOp::Get { key: key.into() }), cx)
        .await
        .unwrap()
    else {
        panic!("preference")
    };
    assert_eq!(value, accepted);
}

#[kg_test]
async fn preference_set_stores_a_boolean(cx: &mut TestAppContext) {
    boolean_preference("confirm-archive", json!(true), cx).await;
}

#[kg_test]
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
        "chat-links-browser",
        "density",
        "main.left-sidebar",
        "main.left-width",
        "main.right-width",
        "main.review-wrap",
    ] {
        let result = op(Op::Preference(PreferenceOp::Get { key: key.into() }), cx).await;
        assert!(result.is_ok(), "help names {key}, which is refused");
    }
}

#[kg_test]
async fn plugin_status_is_a_boolean(cx: &mut TestAppContext) {
    boolean_preference("plugin-status", json!(false), cx).await;
}

#[kg_test]
async fn plugin_safe_mode_is_a_boolean(cx: &mut TestAppContext) {
    boolean_preference("plugin-safe-mode", json!(true), cx).await;
}

#[kg_test]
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

#[kg_test]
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

#[kg_test]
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

#[kg_test]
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

#[kg_test]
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

#[kg_test]
async fn setting_a_preference_emits_a_typed_change_event(cx: &mut TestAppContext) {
    async fn next_preference(
        changes: &mut crate::CoreEventSubscription,
    ) -> kg_domain::prefs::PreferenceChanged {
        loop {
            let crate::CoreEventItem::Event(event) = changes.recv().await else {
                panic!("preference change")
            };
            if let crate::CoreEvent::PreferenceChanged(change) = event.as_ref() {
                return change.clone();
            }
        }
    }
    let fixture = Fixture::new(cx).await;
    let mut changes = fixture
        .workspace
        .read_with(cx, |workspace, _| workspace.subscribe_events());
    op(
        Op::Preference(PreferenceOp::Set {
            key: prefs::NOTIFY.into(),
            value: json!("asks"),
        }),
        cx,
    )
    .await
    .unwrap();
    let change = next_preference(&mut changes).await;
    assert_eq!(change.key, prefs::NOTIFY);
    assert_eq!(change.value, json!("asks"));
    assert_eq!(change.scope(), kg_domain::prefs::PreferenceScope::Shared);
    op(
        Op::Preference(PreferenceOp::Set {
            key: prefs::DENSITY.into(),
            value: json!("compact"),
        }),
        cx,
    )
    .await
    .unwrap();
    let change = next_preference(&mut changes).await;
    assert_eq!(change.key, prefs::DENSITY);
    assert_eq!(
        change.scope(),
        kg_domain::prefs::PreferenceScope::DeviceLocal
    );
}

#[kg_test]
async fn a_socket_cannot_read_or_write_a_device_local_preference(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx).await;
    let (_present, gone) = async_channel::bounded::<()>(1);
    let requester = crate::Requester::new(gone);
    let set = cx.update(|cx| {
        crate::Workspace::dispatch_for(
            Op::Preference(PreferenceOp::Set {
                key: prefs::FONT_UI.into(),
                value: json!("Comic Sans"),
            }),
            Some(requester),
            cx,
        )
    });
    let refused = set.await.unwrap_err();
    assert!(matches!(refused, OpError::Invalid(_)), "{refused}");
    let OpResult::Setting(value) = op(
        Op::Preference(PreferenceOp::Get {
            key: prefs::FONT_UI.into(),
        }),
        cx,
    )
    .await
    .unwrap() else {
        panic!("preference")
    };
    assert_eq!(value, json!(null));

    let (_present, gone) = async_channel::bounded::<()>(1);
    let requester = crate::Requester::new(gone);
    let get = cx.update(|cx| {
        crate::Workspace::dispatch_for(
            Op::Preference(PreferenceOp::Get {
                key: "main.left-width".into(),
            }),
            Some(requester),
            cx,
        )
    });
    let refused = get.await.unwrap_err();
    assert!(matches!(refused, OpError::Invalid(_)), "{refused}");

    let (_present, gone) = async_channel::bounded::<()>(1);
    let requester = crate::Requester::new(gone);
    let shared = cx.update(|cx| {
        crate::Workspace::dispatch_for(
            Op::Preference(PreferenceOp::Set {
                key: prefs::NOTIFY.into(),
                value: json!("asks"),
            }),
            Some(requester),
            cx,
        )
    });
    assert_eq!(shared.await.unwrap(), OpResult::Setting(json!("asks")));
}

#[kg_test]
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
