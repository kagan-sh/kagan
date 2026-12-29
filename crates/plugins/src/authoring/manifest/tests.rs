use serde_json::{Value, json};

use super::check::{plain_line, tool_name};
use super::fetch::Fetch;
use super::*;

#[test]
fn every_area_names_its_own_power() {
    let phrases = [
        Area::Threads,
        Area::Database,
        Area::Process,
        Area::Browser,
        Area::Chat,
        Area::Programs,
    ]
    .map(Area::phrase);
    assert!(phrases.iter().all(|phrase| !phrase.is_empty()));
    let unique: std::collections::BTreeSet<_> = phrases.iter().collect();
    assert_eq!(unique.len(), phrases.len());
    assert_eq!(
        Area::Programs.phrase(),
        "lists your programs, saves new program lines, and asks to remove saved programs"
    );
}

#[test]
fn stored_approval_ignores_legacy_clipboard_read_and_accepts_chat_area() {
    let record = kg_domain::Plugin {
        id: kg_domain::PluginId("dev.test".into()),
        root: std::path::PathBuf::from("/tmp/dev.test"),
        source: "local".into(),
        commit: None,
        enabled: true,
        approved: json!({
            "powers": {
                "clipboard": { "read": false, "write": true },
                "areas": ["threads", "chat"]
            }
        }),
        skills: Vec::new(),
        error: None,
        note: None,
    };
    let grant = approved(&record).expect("legacy approval loads");
    assert!(grant.powers.clipboard.write);
    assert!(grant.powers.areas.contains(&Area::Chat));
}

#[test]
fn the_programs_area_parses_and_grants() {
    let manifest = parsed(&json!({ "powers": { "areas": ["programs"] } }));
    assert!(manifest.powers.areas.contains(&Area::Programs));
    let grant = Grant::of(&manifest);
    let lines = grant.lines();
    assert!(
        lines.iter().any(|line| line
            == "lists your programs, saves new program lines, and asks to remove saved programs"),
        "{lines:?}"
    );
    let empty = Grant::default();
    assert!(!grant.within(&empty));
    assert!(grant.within(&grant));
    let both = grant.intersect(&grant);
    assert!(both.powers.areas.contains(&Area::Programs));
    let neither = grant.intersect(&empty);
    assert!(!neither.powers.areas.contains(&Area::Programs));
}

fn parsed(extra: &Value) -> Manifest {
    let mut value = json!({
        "id": "dev.test",
        "name": "Test",
        "version": "1.0.0",
        "kagan": ">=0.27.0",
        "entry": "main.js",
    });
    let object = value.as_object_mut().expect("object");
    for (key, item) in extra.as_object().expect("extra") {
        object.insert(key.clone(), item.clone());
    }
    serde_json::from_value(value).expect("manifest")
}

#[test]
fn commands_need_an_id_a_title_and_a_unique_id() {
    for commands in [
        json!([{ "id": "", "title": "Title" }]),
        json!([{ "id": "go", "title": " " }]),
        json!([{ "id": "go", "title": "Go" }, { "id": "go", "title": "Again" }]),
    ] {
        let manifest = parsed(&json!({ "commands": commands }));
        assert!(
            matches!(manifest.check_commands(), Err(Error::Invalid(_))),
            "{commands}"
        );
    }
    let manifest = parsed(&json!({ "commands": [{ "id": "go", "title": "Go" }] }));
    assert!(manifest.check_commands().is_ok());
}

#[test]
fn a_command_description_is_optional_and_one_short_line() {
    let ok = parsed(&json!({
        "commands": [{ "id": "improve", "title": "Improve", "description": "Rewrites the draft in place" }]
    }));
    assert!(ok.check_commands().is_ok());
    assert_eq!(
        ok.commands[0].description.as_deref(),
        Some("Rewrites the draft in place")
    );
    let longest = "a".repeat(crate::command::DESCRIPTION_CAP);
    let longest = parsed(&json!({
        "commands": [{ "id": "improve", "title": "Improve", "description": longest }]
    }));
    assert!(longest.check_commands().is_ok());
    for description in [
        " ".to_owned(),
        "two\nlines".to_owned(),
        "a".repeat(crate::command::DESCRIPTION_CAP + 1),
    ] {
        let manifest = parsed(&json!({
            "commands": [{ "id": "improve", "title": "Improve", "description": description }]
        }));
        assert!(
            matches!(
                manifest.check_commands(),
                Err(Error::Invalid(msg)) if msg.contains("improve")
            ),
            "{description:?}"
        );
    }
}

#[test]
fn a_settings_command_needs_when_always() {
    let ok = parsed(&json!({
        "commands": [{
            "id": "run", "title": "Run now", "description": "Runs it.", "settings": true, "when": "always"
        }]
    }));
    assert!(ok.check_commands().is_ok());
    assert!(ok.commands[0].settings);
    let defaulted = parsed(&json!({
        "commands": [{ "id": "run", "title": "Run now", "description": "Runs it.", "settings": true }]
    }));
    assert!(defaulted.check_commands().is_ok());
    let undescribed = parsed(&json!({
        "commands": [{ "id": "run", "title": "Run now", "settings": true }]
    }));
    assert!(
        matches!(undescribed.check_commands(), Err(Error::Invalid(msg)) if msg.contains("description"))
    );
    for when in ["thread", "project"] {
        let manifest = parsed(&json!({
            "commands": [{
                "id": "run", "title": "Run now", "description": "Runs it.", "settings": true, "when": when
            }]
        }));
        assert!(
            matches!(manifest.check_commands(), Err(Error::Invalid(msg)) if msg.contains("settings")),
            "{when}"
        );
    }
}

#[test]
fn hotkey_bindings_are_reserved() {
    let manifest = parsed(&json!({
        "settings": { "$hotkeys": { "type": "boolean", "title": "Keys" } }
    }));
    assert!(matches!(
        manifest.check_hotkeys(),
        Err(Error::Invalid(msg)) if msg.contains("$hotkeys")
    ));
    assert!(parsed(&json!({})).check_hotkeys().is_ok());
}

#[test]
fn tool_names_are_short_identifiers() {
    let longest = "a".repeat(64);
    let too_long = "a".repeat(65);
    for name in ["a", "a-b_c", "A1", longest.as_str()] {
        assert!(tool_name(name), "{name}");
    }
    for name in ["", too_long.as_str(), "a.b", "a b", "ä"] {
        assert!(!tool_name(name), "{name}");
    }
}

#[test]
fn sidecar_programs_appear_in_the_shown_powers() {
    let manifest = parsed(&json!({
        "powers": {
            "fetch": [{ "host": "http://127.0.0.1:47321", "methods": ["GET"] }],
            "sidecar": [{ "program": "codium/bin/codium", "ports": [47321] }]
        }
    }));
    assert!(
        manifest.shown().any(|text| text == "codium/bin/codium"),
        "{:?}",
        manifest.shown().collect::<Vec<_>>()
    );
}

#[test]
fn plain_lines_reject_control_characters() {
    assert!(plain_line("Runs git").is_ok());
    assert!(plain_line("line\nbreak").is_err());
    assert!(plain_line("tab\there").is_err());
}

#[test]
fn native_programs_are_bare_names() {
    let data = tempfile::tempdir().unwrap();
    let bare = parsed(&json!({ "powers": { "run": [{ "program": "git" }] } }));
    assert!(bare.check_native(data.path()).is_ok());
    for program in ["", "bin/git", "../git"] {
        let manifest = parsed(&json!({ "powers": { "run": [{ "program": program }] } }));
        assert!(
            matches!(manifest.check_native(data.path()), Err(Error::Invalid(_))),
            "{program}"
        );
    }
}

#[test]
fn local_fetches_stop_at_the_cap() {
    let fetch = |port: usize| {
        json!({
            "host": format!("http://127.0.0.1:{port}"),
            "methods": ["GET"],
        })
    };
    let at_cap = (1..=LOCAL_FETCH_CAP).map(fetch).collect::<Vec<_>>();
    assert!(
        parsed(&json!({ "powers": { "fetch": at_cap } }))
            .check_fetch()
            .is_ok()
    );
    let over = (1..=LOCAL_FETCH_CAP + 1).map(fetch).collect::<Vec<_>>();
    assert!(matches!(
        parsed(&json!({ "powers": { "fetch": over } })).check_fetch(),
        Err(Error::Invalid(_))
    ));
}

#[test]
fn select_options_need_a_default_that_exists() {
    let empty = parsed(&json!({
        "settings": { "pick": { "type": "select", "title": "Pick", "options": [] } }
    }));
    assert!(matches!(empty.check_options(), Err(Error::Invalid(msg)) if msg.contains("pick")));
    let missing = parsed(&json!({
        "settings": { "pick": {
            "type": "select", "title": "Pick", "options": ["a"], "default": "b"
        } }
    }));
    assert!(matches!(missing.check_options(), Err(Error::Invalid(_))));
    let good = parsed(&json!({
        "settings": { "pick": {
            "type": "select", "title": "Pick", "options": ["a"], "default": "a"
        } }
    }));
    assert!(good.check_options().is_ok());
}

#[test]
fn a_secret_key_may_be_exactly_the_maximum() {
    let build = |key: &str| {
        let mut settings = serde_json::Map::new();
        settings.insert(
            key.to_owned(),
            json!({ "type": "secret", "title": "Secret" }),
        );
        parsed(&json!({ "settings": settings }))
    };
    let longest = "k".repeat(super::settings::MAX_KEY);
    let too_long = "k".repeat(super::settings::MAX_KEY + 1);
    assert!(build(&longest).check_options().is_ok());
    assert!(matches!(
        build(&too_long).check_options(),
        Err(Error::Invalid(_))
    ));
}

#[cfg(unix)]
#[test]
fn skills_must_stay_inside_the_plugin() {
    let dir = tempfile::tempdir().expect("temp");
    let root = dir.path().join("plugin");
    std::fs::create_dir_all(root.join("skills")).expect("skills");
    let outside = dir.path().join("outside");
    std::fs::create_dir_all(&outside).expect("outside");
    std::fs::write(
        outside.join("SKILL.md"),
        "---\nname: outside\ndescription: Outside\n---\nBody",
    )
    .expect("skill");
    std::os::unix::fs::symlink(&outside, root.join("skills/escaped")).expect("link");
    let manifest = parsed(&json!({ "skills": ["skills/escaped"] }));
    assert!(matches!(
        manifest.check_skills(&root),
        Err(Error::Invalid(msg)) if msg.contains("SKILL.md")
    ));
}

#[test]
fn the_approval_text_lists_what_the_plugin_uses() {
    let manifest = parsed(&json!({
        "powers": {
            "run": [{ "program": "git" }],
            "fetch": [{ "host": "example.com", "methods": ["GET"] }],
            "read": ["notes"],
        },
        "settings": { "sounds": { "type": "boolean", "title": "Sounds" } },
    }));
    let shown = manifest.shown().collect::<Vec<_>>();
    for expected in ["Test", "1.0.0", "git", "example.com", "notes", "Sounds"] {
        assert!(shown.contains(&expected), "{expected} in {shown:?}");
    }
}

fn fetch(host: &str) -> Fetch {
    serde_json::from_value(serde_json::json!({ "host": host, "methods": ["GET"] })).expect("fetch")
}

#[test]
fn a_remote_grant_is_https_on_443() {
    let grant = fetch("example.com").view_grant().unwrap();
    assert_eq!(grant.scheme, super::fetch::ViewScheme::Https);
    assert_eq!(grant.host, "example.com");
    assert_eq!(grant.port, 443);
}

#[test]
fn a_loopback_grant_is_http_on_its_port() {
    let grant = fetch("http://127.0.0.1:8080").view_grant().unwrap();
    assert_eq!(grant.scheme, super::fetch::ViewScheme::Http);
    assert_eq!(grant.host, "127.0.0.1");
    assert_eq!(grant.port, 8080);
    let grant = fetch("http://LOCALHOST:8080").view_grant().unwrap();
    assert_eq!(grant.scheme, super::fetch::ViewScheme::Http);
    assert_eq!(grant.host, "127.0.0.1");
    assert_eq!(grant.port, 8080);
}
