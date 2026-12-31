use std::path::Path;

use kg_domain::EventKind;
use serde_json::{Map, Value, json};

use super::cli::USAGE_CAP;
use super::fetch::{
    Area, Env, HARD_MAX_DOWNLOAD_BYTES, MAX_SIDECAR, MAX_SIDECAR_PORTS, Method, ProgramSource,
};
use super::programs::MAX_ALLOW_ENV;
use super::settings::{MAX_KEY, Setting};
use super::{MAX_EVERY, Manifest, Scope};
use crate::command::{CommandKind, CommandWhen, DESCRIPTION_CAP};
use crate::contributions::{Follows, Placement};

fn enum_schema<T: serde::Serialize>(values: &[T]) -> Value {
    let values: Vec<Value> = values
        .iter()
        .map(|value| serde_json::to_value(value).expect("enum value"))
        .collect();
    json!({ "type": "string", "enum": values })
}

macro_rules! enum_values {
    ($name:ident, $ty:ident, [$($variant:ident),+ $(,)?]) => {
        fn $name() -> Value {
            let values = [$($ty::$variant),+];
            for value in &values {
                match value {
                    $($ty::$variant => {}),+
                }
            }
            enum_schema(&values)
        }
    };
}

enum_values!(method_values, Method, [Get, Post]);
enum_values!(
    area_values,
    Area,
    [Threads, Database, Process, Browser, Chat, Programs]
);
enum_values!(program_source_values, ProgramSource, [Path, Data]);
enum_values!(env_values, Env, [Inherit]);
enum_values!(placement_values, Placement, [Left, Right, Center, Footer]);
enum_values!(follows_values, Follows, [Thread]);
enum_values!(scope_values, Scope, [All, Tagged]);
enum_values!(command_kind_values, CommandKind, [Action, Toggle]);
enum_values!(command_when_values, CommandWhen, [Always, Thread, Project]);

fn event_values() -> Value {
    let mut values = vec!["panel.closed".to_owned()];
    values.extend(
        EventKind::LIVE_TYPES
            .iter()
            .map(|kind| format!("thread.{kind}")),
    );
    json!({ "type": "string", "enum": values })
}

fn object_schema(properties: Value, required: &[&str]) -> Value {
    let mut schema = json!({
        "type": "object",
        "additionalProperties": false,
    });
    schema["properties"] = properties;
    if !required.is_empty() {
        schema["required"] = json!(required);
    }
    schema
}

fn array_schema(items: Value) -> Value {
    let mut schema = json!({ "type": "array" });
    schema["items"] = items;
    schema
}

fn ref_schema(name: &str) -> Value {
    json!({ "$ref": format!("#/$defs/{name}") })
}

fn setting_variants() -> Vec<Setting> {
    vec![
        Setting::String {
            title: "Text".into(),
            default: Some("hi".into()),
            multiline: true,
        },
        Setting::Boolean {
            title: "Flag".into(),
            default: Some(true),
        },
        Setting::Number {
            title: "Count".into(),
            default: Some(3.into()),
        },
        Setting::Select {
            title: "Pick".into(),
            options: vec!["a".into()],
            default: Some("a".into()),
        },
        Setting::Folder {
            title: "Folder".into(),
        },
        Setting::Project {
            title: "Project".into(),
        },
        Setting::Provider {
            title: "Provider".into(),
        },
        Setting::Secret {
            title: "Secret".into(),
        },
    ]
}

fn setting_schema(setting: &Setting, required: &[&str], extra: Value) -> Value {
    let tag = serde_json::to_value(setting).expect("setting serializes")["type"].clone();
    let mut properties = Map::new();
    properties.insert("type".into(), json!({ "const": tag }));
    properties.insert("title".into(), json!({ "type": "string" }));
    if let Value::Object(extra) = extra {
        properties.extend(extra);
    }
    let mut all = vec!["type", "title"];
    all.extend_from_slice(required);
    object_schema(Value::Object(properties), &all)
}

fn setting_schemas() -> Value {
    let mut schemas = Vec::new();
    for setting in setting_variants() {
        let schema = match &setting {
            Setting::String { .. } => setting_schema(
                &setting,
                &[],
                json!({
                    "default": { "type": "string" },
                    "multiline": { "type": "boolean" },
                }),
            ),
            Setting::Boolean { .. } => {
                setting_schema(&setting, &[], json!({ "default": { "type": "boolean" } }))
            }
            Setting::Number { .. } => {
                setting_schema(&setting, &[], json!({ "default": { "type": "number" } }))
            }
            Setting::Select { .. } => setting_schema(
                &setting,
                &["options"],
                json!({
                    "options": {
                        "type": "array",
                        "items": { "type": "string" },
                        "minItems": 1,
                    },
                    "default": { "type": "string" },
                }),
            ),
            Setting::Folder { .. }
            | Setting::Project { .. }
            | Setting::Provider { .. }
            | Setting::Secret { .. } => setting_schema(&setting, &[], json!({})),
        };
        schemas.push(schema);
    }
    Value::Array(schemas)
}

fn program_schema() -> Value {
    object_schema(
        json!({
            "program": { "type": "string" },
            "from": program_source_values(),
            "env": env_values(),
            "allowEnv": {
                "type": "array",
                "items": { "type": "string" },
                "uniqueItems": true,
                "maxItems": MAX_ALLOW_ENV,
            },
        }),
        &["program"],
    )
}

fn fetch_schema() -> Value {
    object_schema(
        json!({
            "host": { "type": "string" },
            "methods": {
                "type": "array",
                "items": method_values(),
                "uniqueItems": true,
            },
        }),
        &["host", "methods"],
    )
}

fn download_schema() -> Value {
    object_schema(
        json!({
            "host": { "type": "string" },
            "maxBytes": {
                "type": "integer",
                "minimum": 1,
                "maximum": HARD_MAX_DOWNLOAD_BYTES,
            },
        }),
        &["host", "maxBytes"],
    )
}

fn clipboard_schema() -> Value {
    object_schema(
        json!({
            "write": { "type": "boolean" },
            "read": { "type": "boolean" },
        }),
        &[],
    )
}

fn sidecar_schema() -> Value {
    object_schema(
        json!({
            "program": { "type": "string" },
            "ports": {
                "type": "array",
                "items": { "type": "integer", "minimum": 1, "maximum": 65535 },
                "uniqueItems": true,
                "minItems": 1,
                "maxItems": MAX_SIDECAR_PORTS,
            },
            "allowEnv": {
                "type": "array",
                "items": { "type": "string" },
                "uniqueItems": true,
                "maxItems": MAX_ALLOW_ENV,
            },
        }),
        &["program", "ports"],
    )
}

fn powers_schema() -> Value {
    object_schema(
        json!({
            "run": array_schema(ref_schema("Program")),
            "fetch": array_schema(ref_schema("Fetch")),
            "downloads": array_schema(ref_schema("Download")),
            "clipboard": ref_schema("Clipboard"),
            "areas": {
                "type": "array",
                "items": area_values(),
                "uniqueItems": true,
            },
            "read": array_schema(json!({ "type": "string" })),
            "openUrl": { "type": "boolean" },
            "sidecar": {
                "type": "array",
                "items": ref_schema("Sidecar"),
                "maxItems": MAX_SIDECAR,
            },
        }),
        &[],
    )
}

fn command_schema() -> Value {
    object_schema(
        json!({
            "id": { "type": "string" },
            "title": { "type": "string" },
            "kind": command_kind_values(),
            "description": { "type": "string", "maxLength": DESCRIPTION_CAP },
            "icon": { "type": "string" },
            "key": { "type": "string" },
            "when": command_when_values(),
            "header": { "type": "boolean" },
            "menu": { "type": "boolean" },
            "prompt": { "type": "boolean" },
            "settings": { "type": "boolean" },
        }),
        &["id", "title"],
    )
}

fn cli_group_schema() -> Value {
    object_schema(
        json!({
            "name": { "type": "string" },
            "commands": array_schema(ref_schema("CliCommand")),
        }),
        &["name", "commands"],
    )
}

fn cli_command_schema() -> Value {
    object_schema(
        json!({
            "name": { "type": "string" },
            "usage": { "type": "string", "maxLength": USAGE_CAP },
        }),
        &["name"],
    )
}

fn tool_schema() -> Value {
    object_schema(
        json!({
            "name": { "type": "string" },
            "description": { "type": "string" },
            "input": { "type": "string" },
            "scope": scope_values(),
        }),
        &["name", "description", "input", "scope"],
    )
}

fn schedule_schema() -> Value {
    object_schema(
        json!({
            "id": { "type": "string" },
            "every": { "type": "integer", "minimum": 1, "maximum": MAX_EVERY },
        }),
        &["id", "every"],
    )
}

fn theme_schema() -> Value {
    object_schema(
        json!({
            "id": { "type": "string" },
            "file": { "type": "string" },
        }),
        &["id", "file"],
    )
}

fn panel_schema() -> Value {
    object_schema(
        json!({
            "id": { "type": "string" },
            "title": { "type": "string" },
            "web": { "type": "string" },
            "icon": { "type": "string" },
            "placement": placement_values(),
            "follows": follows_values(),
            "store": { "type": "boolean" },
            "replaces": { "type": "string" },
        }),
        &["id", "title", "placement"],
    )
}

fn status_schema() -> Value {
    object_schema(
        json!({
            "title": { "type": "string" },
            "command": { "type": "string" },
            "icon": { "type": "string" },
        }),
        &["title"],
    )
}

fn contributions_schema() -> Value {
    object_schema(
        json!({
            "panels": array_schema(ref_schema("PanelContribution")),
            "status": ref_schema("StatusContribution"),
        }),
        &[],
    )
}

fn definitions() -> Value {
    json!({
        "Area": area_values(),
        "Clipboard": clipboard_schema(),
        "CliCommand": cli_command_schema(),
        "CliGroup": cli_group_schema(),
        "Command": command_schema(),
        "Contributions": contributions_schema(),
        "Download": download_schema(),
        "Event": event_values(),
        "Fetch": fetch_schema(),
        "PanelContribution": panel_schema(),
        "Powers": powers_schema(),
        "Program": program_schema(),
        "Schedule": schedule_schema(),
        "Setting": { "oneOf": setting_schemas() },
        "Settings": {
            "type": "object",
            "propertyNames": { "maxLength": MAX_KEY },
            "additionalProperties": ref_schema("Setting"),
        },
        "Sidecar": sidecar_schema(),
        "StatusContribution": status_schema(),
        "Theme": theme_schema(),
        "Tool": tool_schema(),
    })
}

fn manifest_schema() -> Value {
    object_schema(
        json!({
            "ui": ref_schema("Contributions"),
            "id": { "type": "string" },
            "name": { "type": "string" },
            "version": { "type": "string" },
            "kagan": { "type": "string" },
            "entry": { "type": "string" },
            "icon": { "type": "string" },
            "instructions": { "type": "string" },
            "instruct": { "type": "boolean" },
            "powers": ref_schema("Powers"),
            "settings": ref_schema("Settings"),
            "tools": array_schema(ref_schema("Tool")),
            "cli": array_schema(ref_schema("CliGroup")),
            "skills": array_schema(json!({ "type": "string" })),
            "commands": array_schema(ref_schema("Command")),
            "events": {
                "type": "array",
                "items": ref_schema("Event"),
                "uniqueItems": true,
            },
            "schedules": array_schema(ref_schema("Schedule")),
            "themes": array_schema(ref_schema("Theme")),
        }),
        &["id", "name", "version", "kagan", "entry"],
    )
}

fn full_schema() -> Value {
    let mut schema = manifest_schema();
    schema["$schema"] = json!("https://json-schema.org/draft/2020-12/schema");
    schema["$id"] = json!("https://kagan.sh/schemas/plugin-manifest.schema.json");
    schema["title"] = json!("kagan plugin manifest");
    schema["$defs"] = definitions();
    schema
}

fn sorted(value: Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut entries: Vec<(String, Value)> = map.into_iter().collect();
            entries.sort_by(|left, right| left.0.cmp(&right.0));
            let mut ordered = Map::new();
            for (key, value) in entries {
                ordered.insert(key, sorted(value));
            }
            Value::Object(ordered)
        }
        Value::Array(items) => Value::Array(items.into_iter().map(sorted).collect()),
        other => other,
    }
}

fn sample_manifest() -> Value {
    json!({
        "id": "dev.example.full",
        "name": "Full",
        "version": "1.0.0",
        "kagan": ">=0.27.0",
        "entry": "main.js",
        "icon": "icons/icon.svg",
        "instructions": "Use the plugin.",
        "instruct": true,
        "ui": {
            "panels": [{
                "id": "board",
                "title": "Board",
                "web": "ui/index.html",
                "icon": "icons/panel.svg",
                "placement": "left",
                "follows": "thread",
                "store": true,
                "replaces": "threads",
            }],
            "status": {
                "title": "Status",
                "command": "run",
                "icon": "icons/status.svg",
            },
        },
        "powers": {
            "run": [{
                "program": "git",
                "from": "path",
                "env": "inherit",
                "allowEnv": ["FOO"],
            }],
            "fetch": [{ "host": "example.com", "methods": ["GET", "POST"] }],
            "downloads": [{ "host": "example.com", "maxBytes": 1024 }],
            "clipboard": { "write": true, "read": true },
            "areas": ["threads", "database", "process", "browser", "chat", "programs"],
            "read": ["~/.claude/projects"],
            "openUrl": true,
            "sidecar": [{
                "program": "bin/server",
                "ports": [47321],
                "allowEnv": ["PORT"],
            }],
        },
        "settings": {
            "text": {
                "type": "string",
                "title": "Text",
                "default": "hi",
                "multiline": true,
            },
            "flag": { "type": "boolean", "title": "Flag", "default": true },
            "count": { "type": "number", "title": "Count", "default": 3 },
            "pick": {
                "type": "select",
                "title": "Pick",
                "options": ["a", "b"],
                "default": "a",
            },
            "folder": { "type": "folder", "title": "Folder" },
            "project": { "type": "project", "title": "Project" },
            "provider": { "type": "provider", "title": "Provider" },
            "token": { "type": "secret", "title": "Token" },
        },
        "tools": [{
            "name": "tool_one",
            "description": "Run it.",
            "input": "schemas/tool.json",
            "scope": "tagged",
        }],
        "cli": [{
            "name": "demo",
            "commands": [{ "name": "open", "usage": "open <path>" }],
        }],
        "skills": ["skills/demo"],
        "commands": [{
            "id": "run",
            "title": "Run",
            "kind": "toggle",
            "description": "Runs it.",
            "icon": "icons/run.svg",
            "key": "secondary-r",
            "when": "always",
            "header": false,
            "menu": false,
            "prompt": false,
            "settings": true,
        }],
        "events": ["panel.closed", "thread.idle"],
        "schedules": [{ "id": "sync", "every": 15 }],
        "themes": [{ "id": "midnight", "file": "themes/midnight.json" }],
    })
}

fn clip(line: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    if chars.len() <= 160 {
        chars.into_iter().collect()
    } else {
        let mut text: String = chars[..157].iter().collect();
        text.push_str("...");
        text
    }
}

fn stale_diff(old: &str, fresh: &str) -> String {
    use std::fmt::Write as _;
    let old_lines: Vec<_> = old.lines().collect();
    let new_lines: Vec<_> = fresh.lines().collect();
    let mut report = String::new();
    let mut changes = 0;
    for number in 1..=old_lines.len().max(new_lines.len()) {
        let before = old_lines.get(number - 1).copied().unwrap_or("<missing>");
        let after = new_lines.get(number - 1).copied().unwrap_or("<missing>");
        if before == after {
            continue;
        }
        changes += 1;
        if changes > 20 {
            let _ = writeln!(report, "... more differing lines omitted");
            break;
        }
        let _ = writeln!(
            report,
            "line {number}\n- expected: {}\n+ actual:   {}",
            clip(before),
            clip(after)
        );
    }
    report
}

#[test]
fn sample_manifest_parses() {
    serde_json::from_value::<Manifest>(sample_manifest()).expect("sample manifest parses");
}

#[test]
fn unknown_top_level_field_is_rejected() {
    let mut value = sample_manifest();
    value["unexpected"] = json!(true);
    assert!(serde_json::from_value::<Manifest>(value).is_err());
}

#[test]
fn manifest_schema_matches_fixture() {
    let rendered = serde_json::to_string_pretty(&sorted(full_schema())).expect("render schema");
    let expected = format!("{rendered}\n");
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/kagan-manifest.schema.json");
    if std::env::var_os("KG_UPDATE_SCHEMAS").is_some() {
        std::fs::create_dir_all(path.parent().expect("fixture folder"))
            .expect("create fixture dir");
        std::fs::write(&path, &expected).expect("write fixture");
    }
    let on_disk = std::fs::read_to_string(&path)
        .unwrap_or_default()
        .replace("\r\n", "\n");
    assert!(
        on_disk == expected,
        "crates/plugins/fixtures/kagan-manifest.schema.json is stale; rerun with KG_UPDATE_SCHEMAS=1 cargo t -p kg-plugins\n{}",
        stale_diff(&on_disk, &expected)
    );
}
