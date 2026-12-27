use gpui::{AnyWindowHandle, AppContext as _, TestAppContext, px, size};
use kg_core::Workspace;
use kg_domain::{KeyPlatform, KeymapOp, Op, OpResult, PluginOp};
use serde_json::{Value, json};

use super::{aria_label, install_twin};
use crate::tests::kagan::{
    NAVIGATOR, click, git, install_navigator, open_settings, open_with_plugins_then, present,
    shows, value_of, wait_until,
};
use crate::tests::plugin::write_plugin_files;

#[gpui::test]
fn cancel_install_with_nothing_installing_says_so(cx: &mut TestAppContext) {
    let (_kagan, _window, _data) = open_with_plugins_then(cx, |_| {});
    let cancel = cx.update(|cx| Workspace::dispatch(Op::Plugin(PluginOp::CancelInstall), cx));
    let error = cx.foreground_executor().block_test(cancel).unwrap_err();
    assert_eq!(
        error,
        kg_domain::OpError::Invalid("no git install is running".into())
    );
}

#[cfg(unix)]
#[gpui::test]
fn a_plugin_name_the_disk_cannot_hold_says_so_plainly(cx: &mut TestAppContext) {
    let (_kagan, _window, data) = open_with_plugins_then(cx, |_| {});
    let name = "a".repeat(300);
    let dir = data.path().join(&name);
    let created = cx.update(|cx| {
        Workspace::dispatch(
            Op::Plugin(PluginOp::New {
                name,
                dir: Some(dir),
            }),
            cx,
        )
    });
    let error = cx.foreground_executor().block_test(created).unwrap_err();
    assert_eq!(
        error,
        kg_domain::OpError::Invalid("the plugin name is too long".into())
    );
}

fn wait_for_approval(cx: &mut TestAppContext) -> kg_core::Approval {
    wait_until(cx, |cx| {
        cx.read(|cx| Workspace::global(cx).read(cx).approvals().next().is_some())
    });
    cx.update(|cx| {
        Workspace::global(cx)
            .read(cx)
            .approvals()
            .next()
            .cloned()
            .unwrap()
    })
}

#[gpui::test]
fn a_suggested_plugin_installs_from_its_subfolder(cx: &mut TestAppContext) {
    let repo = tempfile::tempdir().unwrap();
    write_plugin_files(
        &repo.path().join("plugins/echo"),
        &json!({
            "id": "dev.test.echo", "name": "Echo", "version": "1.0.0", "kagan": ">=0.27.0",
            "entry": "main.js", "instructions": "Test.", "powers": {}
        }),
        "export default class Plugin {}\n",
    );
    git(repo.path(), &["init", "--quiet", "--initial-branch=main"]);
    git(repo.path(), &["add", "."]);
    git(repo.path(), &["commit", "--quiet", "-m", "one"]);
    let source = format!(
        "git:{}@main",
        kg_plugins::git_daemon_url(repo.path()).unwrap()
    );
    let (kagan, window, _data) = open_with_plugins_then(cx, |_| {});
    kagan.update(cx, |kagan, cx| {
        kagan.install_source_for_test(source, Some("plugins/echo".into()), cx);
    });
    let approval = wait_for_approval(cx);
    assert_eq!(approval.title, "Install Echo 1.0.0 (dev.test.echo)?");
    let accepted =
        cx.update(|cx| Workspace::answer_standalone(approval.id.clone(), "approve".into(), cx));
    cx.foreground_executor().block_test(accepted).unwrap();
    open_settings(cx, window);
    click(cx, window, "settings-section-installed");
    wait_until(cx, |cx| present(cx, window, "plugin-row-dev.test.echo"));
}

#[gpui::test]
fn an_index_added_in_settings_finds_a_plugin_and_install_asks_for_approval(
    cx: &mut TestAppContext,
) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, |_| {});
    let team = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(team.path().join(".kagan")).unwrap();
    std::fs::write(
        team.path().join(".kagan/index.json"),
        json!({
            "schemaVersion": 1,
            "name": "team",
            "plugins": [{ "name": "echo", "description": "Echoes text", "source": "echo" }]
        })
        .to_string(),
    )
    .unwrap();
    write_plugin_files(
        &team.path().join("echo"),
        &json!({
            "id": "dev.test.echo", "name": "Echo", "version": "1.0.0", "kagan": ">=0.27.0",
            "entry": "main.js", "instructions": "Test.",
            "powers": { "clipboard": { "write": true } }
        }),
        "export default class Plugin {}\n",
    );
    let location = dunce::canonicalize(team.path())
        .unwrap()
        .display()
        .to_string();

    open_settings(cx, window);
    click(cx, window, "settings-section-installed");
    cx.run_until_parked();
    click(cx, window, "plugin-indexes-toggle");
    cx.run_until_parked();
    assert!(!shows(cx, window, "plugin-search"), "no index, no search");
    click(cx, window, "plugin-index");
    cx.simulate_input(window, &location);
    cx.simulate_keystrokes(window, "enter");
    wait_until(cx, |cx| shows(cx, window, "setting-row-index-0"));
    assert_eq!(value_of(cx, window, "plugin-index"), Some(String::new()));

    click(cx, window, "plugin-search");
    cx.simulate_input(window, "echo");
    click(cx, window, "plugin-search-run");
    wait_until(cx, |cx| {
        present(cx, window, "plugin-listing-install-team/echo")
    });
    click(cx, window, "plugin-listing-install-team/echo");
    let approval = wait_for_approval(cx);
    assert_eq!(approval.title, "Install Echo 1.0.0 (dev.test.echo)?");
    let detail = approval.detail.as_ref().expect("the card's parts");
    assert!(
        detail
            .source
            .as_deref()
            .is_some_and(|source| source.contains(", listed by index team at ")),
        "{:?}",
        detail.source
    );
    assert!(detail.path.is_some());
    let accepted =
        cx.update(|cx| Workspace::answer_standalone(approval.id.clone(), "approve".into(), cx));
    cx.foreground_executor().block_test(accepted).unwrap();
    wait_until(cx, |cx| present(cx, window, "plugin-row-dev.test.echo"));

    click(cx, window, "plugin-index-remove-0");
    wait_until(cx, |cx| !present(cx, window, "setting-row-index-0"));
    assert!(
        !present(cx, window, "plugin-listing-install-team/echo"),
        "a removed index's results go"
    );
}

pub(in crate::tests) fn nav(command: &str) -> String {
    format!("shortcut-plugin-{NAVIGATOR}-{command}")
}

pub(in crate::tests) fn nav_note(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    command: &str,
) -> Option<String> {
    aria_label(
        cx,
        window,
        &format!("setting-row-plugin-{NAVIGATOR}-{command}-note"),
    )
}

/// The keycaps a row shows for a written key text, as its label reads them.
pub(in crate::tests) fn keycap(key: &str) -> String {
    key.split_whitespace()
        .map(|key| {
            crate::design::Kbd::format(&crate::keys::parse_chord(key, KeyPlatform::host()).unwrap())
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub(in crate::tests) fn plugin_keys(cx: &mut TestAppContext) -> Value {
    let get = cx.update(|cx| Workspace::dispatch(Op::Keymap(KeymapOp::Get), cx));
    match cx.foreground_executor().block_test(get).unwrap() {
        OpResult::Setting(value) => value["plugins"].clone(),
        other => panic!("{other:?}"),
    }
}

pub(in crate::tests) fn keyboard_with_navigator(
    cx: &mut TestAppContext,
) -> (AnyWindowHandle, tempfile::TempDir) {
    let (_kagan, window, data) = open_with_plugins_then(cx, |data| {
        install_navigator(data);
        install_twin(data);
    });
    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    cx.run_until_parked();
    open_settings(cx, window);
    click(cx, window, "settings-section-keyboard");
    (window, data)
}

#[gpui::test]
fn a_bad_index_address_is_named_beside_its_field(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, |_| {});
    open_settings(cx, window);
    click(cx, window, "settings-section-installed");
    cx.run_until_parked();
    click(cx, window, "plugin-indexes-toggle");
    cx.run_until_parked();
    let height = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, _| {
            crate::ui_registry::find(
                window,
                &gpui::ElementId::Name("setting-row-index-add".into()),
            )
            .map(|element| element.bounds.size.height.as_f32())
        })
        .unwrap()
    };
    let before = height(cx);
    assert!(before.is_some(), "the add row is measured");
    click(cx, window, "plugin-index");
    cx.simulate_input(window, "banana");
    cx.simulate_keystrokes(window, "enter");
    wait_until(cx, |cx| {
        aria_label(cx, window, "plugin-index-error").is_some()
    });
    assert_eq!(height(cx), before, "the error must not resize the add row");
    assert!(
        aria_label(cx, window, "setting-row-index-add-note")
            .is_some_and(|note| note.contains("Private repositories")),
        "the help text stays while the error shows"
    );
    let error = aria_label(cx, window, "plugin-index-error").unwrap_or_default();
    assert!(error.starts_with("banana is not a folder"), "{error}");
    assert!(!error.contains("os error"), "{error}");
    cx.simulate_input(window, "x");
    wait_until(cx, |cx| {
        aria_label(cx, window, "plugin-index-error").is_none()
    });
}
