use std::path::Path;

use super::TestContext as TestAppContext;
use kg_domain::{ConfigOp, Op, OpResult, PluginId, PluginOp};
use serde_json::{Value, json};

use super::{ID, installed, open, read_manifest, run, write_plugin};
use crate::manifest::Setting;

fn manifest(settings: &Value) -> Value {
    json!({
        "id": ID,
        "name": "Echo",
        "version": "1.0.0",
        "kagan": ">=0.27.0",
        "entry": "main.js",
        "instructions": "Echo things back.",
        "powers": {},
        "settings": settings,
    })
}

fn plugin(settings: &Value) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    write_plugin(dir.path(), &manifest(settings));
    dir
}

fn refused(root: &Path) -> String {
    read_manifest(root).unwrap_err().to_string()
}

#[test]
fn a_string_setting_may_be_multiline() {
    let dir = plugin(&json!({
        "notes": {
            "type": "string",
            "title": "Notes",
            "multiline": true,
            "default": "one\ntwo"
        },
        "retries": {
            "type": "number",
            "title": "Retries",
            "default": 3
        }
    }));
    let manifest = read_manifest(dir.path()).unwrap();
    let notes = manifest.settings.get("notes").unwrap();
    assert!(matches!(
        notes,
        Setting::String {
            multiline: true,
            ..
        }
    ));
    let retries = manifest.settings.get("retries").unwrap();
    assert_eq!(retries.default_value(), json!(3));
}

#[test]
fn multiline_is_refused_on_the_wrong_setting_and_schema_is_refused() {
    let cases = [
        (
            json!({ "token": { "type": "secret", "title": "Token", "multiline": true } }),
            "setting token cannot be multiline",
        ),
        (
            json!({ "sounds": { "type": "boolean", "title": "Sounds", "multiline": true } }),
            "setting sounds: multiline works on a string setting only",
        ),
    ];
    for (settings, expected) in cases {
        let dir = plugin(&settings);
        let error = refused(dir.path());
        assert!(error.contains(expected), "{settings}: {error}");
    }
    for settings in [
        json!({ "notes": { "type": "string", "title": "Notes", "schema": { "type": "string" } } }),
        json!({ "retries": { "type": "number", "title": "Retries", "schema": { "type": "number" } } }),
        json!({ "sounds": { "type": "boolean", "title": "Sounds", "schema": {} } }),
    ] {
        let dir = plugin(&settings);
        let error = refused(dir.path());
        assert!(
            error.contains("unknown field `schema`"),
            "{settings}: {error}"
        );
    }
}

fn config(op: ConfigOp) -> Op {
    Op::Plugin(PluginOp::Config {
        id: PluginId(ID.into()),
        op,
        thread_id: None,
    })
}

fn assert_config_refused(cx: &mut TestAppContext, key: &str, value: serde_json::Value) {
    let error = run(
        cx,
        config(ConfigOp::Set {
            key: key.into(),
            value: Some(value),
        }),
    )
    .unwrap_err();
    assert!(
        error.to_string().contains(&format!("setting {key}")),
        "{error}"
    );
}

#[test]
fn config_set_accepts_unconstrained_strings_and_numbers() {
    TestAppContext::run(|cx| {
        let dir = plugin(&json!({
            "notes": {
                "type": "string",
                "title": "Notes",
                "multiline": true
            },
            "retries": {
                "type": "number",
                "title": "Retries"
            }
        }));
        open(cx, &[installed(dir.path())]);

        for (key, value) in [
            ("notes", json!("one\ntwo")),
            ("notes", json!("far too many characters")),
            ("retries", json!(9)),
            ("retries", json!(2.5)),
        ] {
            run(
                cx,
                config(ConfigOp::Set {
                    key: key.into(),
                    value: Some(value.clone()),
                }),
            )
            .unwrap();
            assert_eq!(
                run(cx, config(ConfigOp::Get { key: key.into() })).unwrap(),
                OpResult::Setting(value)
            );
        }
        for (key, value) in [("notes", json!(3)), ("retries", json!("three"))] {
            assert_config_refused(cx, key, value);
        }
    });
}

#[test]
fn config_set_checks_select_project_and_secret_settings() {
    TestAppContext::run(|cx| {
        let dir = plugin(&json!({
            "mode": { "type": "select", "title": "Mode", "options": ["fast", "slow"] },
            "board": { "type": "project", "title": "Board" },
            "token": { "type": "secret", "title": "Token" },
            "name": { "type": "string", "title": "Name" }
        }));
        open(cx, &[installed(dir.path())]);

        for (key, value) in [
            ("mode", json!("fast")),
            ("board", json!("prj_test")),
            ("name", json!("kagan")),
            ("token", json!("s3cret")),
        ] {
            run(
                cx,
                config(ConfigOp::Set {
                    key: key.into(),
                    value: Some(value),
                }),
            )
            .unwrap();
        }
        assert_eq!(
            run(cx, config(ConfigOp::Get { key: "mode".into() })).unwrap(),
            OpResult::Setting(json!("fast"))
        );
        assert_eq!(
            run(
                cx,
                config(ConfigOp::Get {
                    key: "board".into()
                })
            )
            .unwrap(),
            OpResult::Setting(json!("prj_test"))
        );

        for (key, value) in [
            ("mode", json!("other")),
            ("board", json!("")),
            ("board", json!("a\nb")),
            ("name", json!(3)),
            ("token", json!("")),
        ] {
            assert_config_refused(cx, key, value);
        }
    });
}
