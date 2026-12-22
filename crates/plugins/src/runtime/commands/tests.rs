use std::collections::BTreeMap;

use kg_domain::{OpError, PluginId};
use serde_json::{Value, json};

use super::{Command, CommandContribution, CommandKind, CommandWhen};
use crate::host::CommandState;

fn read(commands: &Value) -> Result<crate::manifest::Manifest, OpError> {
    let dir = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let manifest = json!({
        "id": "dev.test.menu",
        "name": "Menu",
        "version": "1.0.0",
        "kagan": ">=0.27.0",
        "entry": "main.js",
        "commands": commands,
    });
    std::fs::write(dir.path().join("kagan.json"), manifest.to_string()).unwrap();
    std::fs::write(
        dir.path().join("main.js"),
        "export default class Plugin {}\n",
    )
    .unwrap();
    crate::manifest::read(dir.path(), data.path())
}

#[test]
fn a_menu_command_needs_when_thread() {
    for when in [None, Some("always"), Some("project")] {
        let mut command = json!({ "id": "notes", "title": "Notes", "menu": true });
        if let Some(when) = when {
            command["when"] = when.into();
        }
        let error = read(&json!([command])).unwrap_err().to_string();
        assert!(
            error.contains("a menu command needs when thread"),
            "{when:?}: {error}"
        );
    }
}

#[test]
fn a_menu_command_is_accepted_with_when_thread() {
    let manifest = read(&json!([
        { "id": "notes", "title": "Notes", "when": "thread", "menu": true }
    ]))
    .unwrap();
    assert!(manifest.commands[0].menu);
    assert!(!manifest.commands[0].header);
}

#[test]
fn a_command_carries_its_description_to_its_contribution() {
    let manifest = read(&json!([
        { "id": "improve", "title": "Improve", "when": "thread", "prompt": true,
          "description": "Rewrites the draft in place" }
    ]))
    .unwrap();
    let contribution = CommandContribution::of(
        &PluginId("dev.test.menu".into()),
        &manifest.commands[0],
        &BTreeMap::new(),
    );
    assert_eq!(
        contribution.description.as_deref(),
        Some("Rewrites the draft in place")
    );
}

#[test]
fn a_command_carries_its_placement_to_its_contribution() {
    let command = |header, menu| Command {
        id: "notes".into(),
        title: "Notes".into(),
        kind: CommandKind::Action,
        description: None,
        icon: None,
        key: None,
        when: CommandWhen::Thread,
        header,
        menu,
        prompt: false,
        settings: false,
    };
    let plugin = PluginId("dev.test.menu".into());
    let both = CommandContribution::of(&plugin, &command(true, true), &BTreeMap::new());
    assert!(both.header && both.menu);
    let neither = CommandContribution::of(&plugin, &command(false, false), &BTreeMap::new());
    assert!(!neither.header && !neither.menu);
}

#[test]
fn a_command_kind_defaults_to_action_and_accepts_toggle() {
    let preset = read(&json!([
        { "id": "plain", "title": "Plain", "when": "thread", "prompt": true },
        { "id": "stage", "title": "Stage", "kind": "toggle", "when": "thread", "prompt": true }
    ]))
    .unwrap();
    assert_eq!(preset.commands[0].kind, CommandKind::Action);
    assert_eq!(preset.commands[1].kind, CommandKind::Toggle);
    let error = read(&json!([
        { "id": "odd", "title": "Odd", "kind": "loud", "when": "thread" }
    ]))
    .unwrap_err()
    .to_string();
    assert!(
        error.contains("toggle") || error.contains("action"),
        "{error}"
    );
}

#[test]
fn thread_state_overrides_global_state_and_title() {
    let first = kg_domain::ThreadId("thr_1".into());
    let second = kg_domain::ThreadId("thr_2".into());
    let mut state = CommandState::default();
    assert_eq!(state.on(None), None);
    state.set_on(None, true);
    state.set_on(Some(first.clone()), false);
    assert_eq!(state.on(None), Some(true));
    assert_eq!(state.on(Some(&first)), Some(false));
    assert_eq!(state.on(Some(&second)), Some(true));

    state.set_title(None, "Global".into());
    state.set_title(Some(first.clone()), "Thread".into());
    assert_eq!(state.title(None), Some("Global"));
    assert_eq!(state.title(Some(&first)), Some("Thread"));
    assert_eq!(state.title(Some(&second)), Some("Global"));
}

#[test]
fn command_title_validation_caps_length_and_refuses_unsafe_characters() {
    assert!(super::checked_command_title("Stage").is_ok());
    assert!(super::checked_command_title(&"x".repeat(40)).is_ok());
    let long = super::checked_command_title(&"x".repeat(41))
        .unwrap_err()
        .to_string();
    assert!(long.contains("40"), "{long}");
    assert!(super::checked_command_title("   ").is_err());
    assert!(super::checked_command_title("a\nb").is_err());
    assert!(super::checked_command_title("a\u{202E}b").is_err());
}
