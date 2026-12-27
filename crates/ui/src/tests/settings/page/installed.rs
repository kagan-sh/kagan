use std::path::Path;

use gpui::{AnyWindowHandle, AppContext as _, ElementId, TestAppContext};
use kg_core::Workspace;
use kg_domain::{Appearance, Op, PluginId, PluginOp, ThemeOp};
use serde_json::{Value, json};

use super::{aria_label, install_plugins, run_op};
use crate::tests::kagan::{
    click, disabled, focused_of, label, open, open_settings, open_with_plugins_then, present,
    press_key, shows, value_of, wait_until,
};
use crate::tests::plugin::{insert_plugin, install_plugin, plugin};

const PREFS: &str = "dev.test.prefs";

#[gpui::test]
fn the_install_button_waits_for_a_source(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, |_| {});
    cx.run_until_parked();
    open_settings(cx, window);
    click(cx, window, "settings-section-installed");
    click(cx, window, "plugin-install-open");
    cx.run_until_parked();
    assert_eq!(disabled(cx, window, "plugin-install"), Some(true));
    click(cx, window, "plugin-source");
    cx.simulate_input(window, "feat/");
    cx.run_until_parked();
    assert_eq!(disabled(cx, window, "plugin-install"), Some(false));
    cx.simulate_keystrokes(window, "backspace backspace backspace backspace backspace");
    cx.run_until_parked();
    assert_eq!(disabled(cx, window, "plugin-install"), Some(true));
}

#[gpui::test]
fn installed_names_what_a_plugin_adds_and_the_two_ways_to_get_one(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-installed");
    cx.run_until_parked();
    assert_eq!(label(cx, window, "installed-empty"), "No plugins yet.");
    assert_eq!(
        label(cx, window, "installed-empty-line"),
        "Plugins add panels, pages, commands and tools."
    );
    assert!(present(cx, window, "plugin-install-open"));
    assert!(present(cx, window, "plugin-empty-make"));
}

// The page's own heading names the section, so the first card adds none: one heading, not two.
#[gpui::test]
fn the_installed_page_names_the_section_once(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-installed");
    cx.run_until_parked();
    assert!(present(cx, window, "settings-section-heading"));
    assert!(
        !present(cx, window, "settings-heading-installed"),
        "the card repeats the page's own name"
    );
}

#[gpui::test]
fn the_plugins_page_keeps_the_safe_mode_switch_visible(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    assert_eq!(label(cx, window, "settings-section-installed"), "Plugins");
    click(cx, window, "settings-section-installed");
    assert_eq!(label(cx, window, "setting-row-safe-mode"), "Safe mode");
    assert!(present(cx, window, "plugin-safe-mode"));
    assert_eq!(
        value_of(cx, window, "plugin-safe-mode").as_deref(),
        Some("off")
    );
}

// An install that waits for the person names the plugin, and the question above owns the one
// Cancel, so two controls never end the same request 120 points apart.
#[gpui::test]
fn an_install_that_waits_for_approval_names_the_plugin(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open_with_plugins_then(cx, |_| {});
    let folder = data.path().join("clock-lab");
    run_op(
        cx,
        Op::Plugin(PluginOp::New {
            name: "clock-lab".into(),
            dir: Some(folder.clone()),
        }),
    );
    open_settings(cx, window);
    click(cx, window, "settings-section-installed");
    let installing = install_plugin(cx, &folder.display().to_string());
    wait_until(cx, |cx| waiting(cx).is_some());
    let note = aria_label(cx, window, "setting-row-install-waiting-note").unwrap_or_default();
    assert!(note.contains("clock-lab"), "the plugin's name: {note}");
    assert!(
        !note.contains(&folder.display().to_string()),
        "the row names no machine path: {note}"
    );
    assert!(note.contains("Cancel"), "{note}");
    assert!(
        !present(cx, window, "plugin-install-cancel"),
        "the question above draws the one Cancel"
    );
    let approval = waiting(cx).expect("the question");
    click(cx, window, &format!("answer-{}-decline", approval.0));
    wait_until(cx, |cx| waiting(cx).is_none());
    cx.run_until_parked();
    assert!(!present(cx, window, "setting-row-install-waiting"));
    assert!(
        present(cx, window, "plugin-install-open"),
        "the form is back"
    );
    // The card's decline ends the op, as it does on any other install.
    assert!(cx.foreground_executor().block_test(installing).is_err());
}

#[gpui::test]
fn plugin_indexes_wait_behind_advanced(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-installed");
    cx.run_until_parked();
    assert!(!present(cx, window, "setting-row-index-add"));
    click(cx, window, "plugin-indexes-toggle");
    cx.run_until_parked();
    assert!(present(cx, window, "setting-row-index-add"));
}

// An empty field cannot be added: the button waits for an address, and Enter says what one looks
// like instead of leaving the row dead.
#[gpui::test]
fn adding_an_index_with_an_empty_field_says_what_to_type(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-installed");
    click(cx, window, "plugin-indexes-toggle");
    cx.run_until_parked();
    assert_eq!(disabled(cx, window, "plugin-index-add"), Some(true));
    click(cx, window, "plugin-index");
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    let error = aria_label(cx, window, "plugin-index-error").unwrap_or_default();
    assert!(error.starts_with("Type a folder"), "{error}");
    assert_eq!(disabled(cx, window, "plugin-index-add"), Some(true));
    cx.simulate_input(window, "/tmp/index");
    cx.run_until_parked();
    assert_eq!(disabled(cx, window, "plugin-index-add"), Some(false));
    assert_eq!(aria_label(cx, window, "plugin-index-error"), None);
}

// `New plugin…` under Settings comes back to Installed when its ask is left, not to the welcome
// window, and Cancel takes the same way back.
#[gpui::test]
fn the_plugin_ask_returns_to_installed_on_escape_and_cancel(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-installed");
    cx.run_until_parked();
    click(cx, window, "settings-new-plugin");
    wait_until(cx, |cx| shows(cx, window, "plugin-ask"));
    press_key(cx, window, "escape");
    wait_until(cx, |cx| shows(cx, window, "settings-title"));
    assert!(!present(cx, window, "welcome-title"));
    assert!(
        present(cx, window, "plugin-install-open"),
        "back on Installed"
    );
    assert_eq!(focused_of(cx, window, "settings-sections"), Some(true));
    click(cx, window, "settings-new-plugin");
    wait_until(cx, |cx| shows(cx, window, "plugin-ask"));
    click(cx, window, "start-cancel");
    wait_until(cx, |cx| shows(cx, window, "settings-title"));
    assert!(present(cx, window, "settings-new-plugin"));
    // With a thread behind Settings, leaving the ask still gives the page back, not the thread.
    press_key(cx, window, "escape");
    cx.run_until_parked();
    let thread = crate::tests::kagan::run_shell(cx);
    click(cx, window, &format!("thread-{}", thread.0));
    open_settings(cx, window);
    cx.run_until_parked();
    click(cx, window, "settings-section-installed");
    click(cx, window, "settings-new-plugin");
    wait_until(cx, |cx| shows(cx, window, "plugin-ask"));
    press_key(cx, window, "escape");
    wait_until(cx, |cx| shows(cx, window, "settings-title"));
    assert_eq!(focused_of(cx, window, "settings-sections"), Some(true));
}

// Only Cancel and Escape take the ask's own way back: choosing a thread shows that thread, as
// clicking any thread row does, and the page does not come back over it.
#[gpui::test]
fn choosing_a_thread_while_the_plugin_ask_is_open_shows_it(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let thread = crate::tests::kagan::run_shell(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-installed");
    cx.run_until_parked();
    click(cx, window, "settings-new-plugin");
    wait_until(cx, |cx| shows(cx, window, "plugin-ask"));
    click(cx, window, &format!("thread-{}", thread.0));
    wait_until(cx, |cx| shows(cx, window, "thread-title"));
    assert!(!present(cx, window, "settings-title"), "the page came back");
}

#[gpui::test]
fn an_enabled_plugin_says_what_it_added_without_a_side(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_plugins);
    cx.run_until_parked();
    open_settings(cx, window);
    click(cx, window, "settings-section-installed");
    let note = aria_label(cx, window, &format!("setting-row-{PREFS}-note")).unwrap_or_default();
    assert_eq!(note, "Adds 8 settings.");
    assert!(!note.starts_with("On"), "{note}");
    assert!(!note.contains("right") && !note.contains("left"), "{note}");
}

#[gpui::test]
fn plugin_settings_follow_the_order_in_the_manifest(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_ordered);
    cx.run_until_parked();
    open_settings(cx, window);
    click(cx, window, "settings-section-plugin-dev.example.order");
    let zeta = row_top(cx, window, "setting-row-dev.example.order/zeta");
    let alpha = row_top(cx, window, "setting-row-dev.example.order/alpha");
    assert!(zeta < alpha, "zeta {zeta} then alpha {alpha}");
    run_op(
        cx,
        Op::Plugin(PluginOp::Reload {
            id: PluginId("dev.example.order".into()),
            thread_id: None,
        }),
    );
    let zeta = row_top(cx, window, "setting-row-dev.example.order/zeta");
    let alpha = row_top(cx, window, "setting-row-dev.example.order/alpha");
    assert!(zeta < alpha, "reload kept zeta {zeta} before alpha {alpha}");
}

#[gpui::test]
fn a_folder_row_does_not_update_from_its_key(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_plugins);
    cx.run_until_parked();
    open_settings(cx, window);
    click(cx, window, "settings-section-installed");
    let before = cx.update(|cx| {
        kg_plugins::PluginHost::global(cx)
            .read(cx)
            .generation(&PluginId(PREFS.into()))
    });
    click(cx, window, &format!("plugin-row-{PREFS}"));
    cx.simulate_keystrokes(window, "u");
    cx.run_until_parked();
    let after = cx.update(|cx| {
        kg_plugins::PluginHost::global(cx)
            .read(cx)
            .generation(&PluginId(PREFS.into()))
    });
    assert_eq!(before, after);
}

fn git_repo_with_plugin() -> (tempfile::TempDir, String) {
    let repo = tempfile::tempdir().unwrap();
    git(repo.path(), &["init", "--quiet", "--initial-branch=main"]);
    write_git_plugin(repo.path(), false);
    git(repo.path(), &["add", "."]);
    git(repo.path(), &["commit", "--quiet", "-m", "one"]);
    let source = format!(
        "git:{}@main",
        kg_plugins::git_daemon_url(repo.path()).unwrap()
    );
    (repo, source)
}

fn installed_git_plugin(
    cx: &mut TestAppContext,
) -> (AnyWindowHandle, tempfile::TempDir, tempfile::TempDir) {
    let (repo, source) = git_repo_with_plugin();
    let (_kagan, window, data) = open_with_plugins_then(cx, |_| {});
    cx.run_until_parked();
    open_settings(cx, window);
    click(cx, window, "settings-section-installed");
    let installing = cx.update(|cx| {
        Workspace::dispatch(
            Op::Plugin(PluginOp::Install {
                source,
                plugin: None,
                thread_id: None,
            }),
            cx,
        )
    });
    cx.run_until_parked();
    approve_waiting(cx);
    cx.foreground_executor().block_test(installing).unwrap();
    cx.run_until_parked();
    (window, data, repo)
}

#[gpui::test]
fn update_all_keeps_its_outcome_note_after_the_follow_up_check(cx: &mut TestAppContext) {
    let (window, _data, repo) = installed_git_plugin(cx);

    write_git_plugin(repo.path(), true);
    git(repo.path(), &["commit", "--quiet", "-am", "two"]);
    click(cx, window, "plugin-updates-check");
    wait_until(cx, |cx| present(cx, window, "plugin-updates-all"));
    click(cx, window, "plugin-updates-all");
    wait_until(cx, |cx| {
        present(cx, window, "plugin-updates-check")
            && disabled(cx, window, "plugin-updates-check") == Some(false)
            && aria_label(cx, window, "setting-row-plugin-updates-note")
                .is_some_and(|note| note.contains("needs approval"))
    });
    let note = aria_label(cx, window, "setting-row-plugin-updates-note").unwrap_or_default();
    assert!(note.contains("needs approval"), "{note:?}");
}

#[gpui::test]
fn a_git_plugin_offers_update_and_a_new_power_waits_in_settings(cx: &mut TestAppContext) {
    let (window, _data, repo) = installed_git_plugin(cx);
    click(cx, window, "plugin-details-dev.example.git");
    assert!(present(cx, window, "plugin-update-dev.example.git"));
    click(cx, window, "plugin-row-dev.example.git");
    cx.simulate_keystrokes(window, "u");
    cx.run_until_parked();
    assert!(waiting(cx).is_none(), "the same commit does not ask again");

    write_git_plugin(repo.path(), true);
    git(repo.path(), &["commit", "--quiet", "-am", "two"]);
    click(cx, window, "plugin-row-dev.example.git");
    cx.simulate_keystrokes(window, "u");
    cx.run_until_parked();
    let question = waiting(cx).expect("a new power waits");
    assert!(
        shows(cx, window, &format!("question-{}", question.0)),
        "the approval is in Settings"
    );
}

pub(in crate::tests) fn git(dir: &std::path::Path, args: &[&str]) {
    let output = std::process::Command::new("git")
        .current_dir(dir)
        .args(["-c", "user.name=test", "-c", "user.email=test@example.com"])
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
}

pub(in crate::tests) fn write_git_plugin(dir: &std::path::Path, clipboard: bool) {
    let powers = if clipboard {
        r#"{ "clipboard": { "write": true } }"#
    } else {
        "{}"
    };
    std::fs::write(
        dir.join("kagan.json"),
        format!(
            r#"{{
                "id": "dev.example.git",
                "name": "Git",
                "version": "1.0.0",
                "kagan": ">=0.27.0",
                "entry": "main.js",
                "instructions": "Git.",
                "powers": {powers}
            }}"#
        ),
    )
    .unwrap();
    std::fs::write(dir.join("main.js"), "export default class Plugin {}\n").unwrap();
}

pub(in crate::tests) fn press(cx: &mut TestAppContext, window: AnyWindowHandle, name: &str) {
    cx.update_window(window, |_, window, cx| {
        crate::ui_dispatch::click(window, &ElementId::Name(name.to_owned().into()), cx)
            .unwrap_or_else(|error| panic!("{name}: {error}"));
    })
    .unwrap();
}

pub(in crate::tests) fn choose_folder(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    path: &Path,
) {
    cx.update_window(window, |_, window, cx| {
        crate::ui_dispatch::click(
            window,
            &ElementId::Name(format!("choose-{PREFS}/folder").into()),
            cx,
        )
        .unwrap();
    })
    .unwrap();
    assert!(cx.did_prompt_for_paths());
    let path = path.to_path_buf();
    cx.simulate_path_prompt_response(move |_| Some(vec![path]));
}

pub(in crate::tests) fn host_setting(cx: &mut TestAppContext, key: &str) -> Value {
    cx.update(|cx| {
        kg_plugins::PluginHost::global(cx)
            .read(cx)
            .settings(&PluginId(PREFS.into()))
            .into_iter()
            .find(|(name, _, _)| name == key)
            .map_or(Value::Null, |(_, _, value)| value)
    })
}

pub(in crate::tests) fn approval_count(cx: &mut TestAppContext) -> usize {
    cx.update(|cx| Workspace::global(cx).read(cx).approvals().count())
}

pub(in crate::tests) fn until_saved(cx: &mut TestAppContext, key: &str, want: &Value) {
    for _ in 0..200 {
        if &host_setting(cx, key) == want {
            return;
        }
        assert!(cx.background_executor.tick(), "{key} never reached {want}");
    }
    panic!("{key} stayed {}", host_setting(cx, key));
}

pub(in crate::tests) fn canonical(path: &Path) -> String {
    dunce::canonicalize(path).unwrap().display().to_string()
}

pub(in crate::tests) fn approve_waiting(cx: &mut TestAppContext) {
    let id = waiting(cx).expect("an approval is waiting");
    let answer = cx.update(|cx| Workspace::answer_standalone(id, "approve".into(), cx));
    cx.foreground_executor().block_test(answer).unwrap();
    cx.run_until_parked();
}

pub(in crate::tests) fn waiting(
    cx: &mut TestAppContext,
) -> Option<kg_domain::PendingInteractionId> {
    cx.update(|cx| {
        Workspace::global(cx)
            .read(cx)
            .approvals()
            .next()
            .map(|approval| approval.id.clone())
    })
}

pub(in crate::tests) fn bound_keycap(cx: &mut TestAppContext, action: &str) -> String {
    cx.update(|cx| {
        let held = cx.key_bindings();
        let bindings = held.borrow();
        let stroke = bindings.bindings().find(|binding| {
            let name = binding.action().name();
            name.rsplit("::").next() == Some(action) && crate::kagan::is_chord(binding.action())
        });
        stroke.map_or_default(|binding| {
            binding
                .keystrokes()
                .iter()
                .map(|key| crate::design::Kbd::format(key.inner()))
                .collect::<Vec<_>>()
                .join(" ")
        })
    })
}

pub(in crate::tests) fn set_theme(cx: &mut TestAppContext, theme: &str) {
    let set = cx.update(|cx| {
        Workspace::dispatch(
            Op::Theme(ThemeOp::Set {
                theme: theme.into(),
                mode: Appearance::System,
            }),
            cx,
        )
    });
    cx.foreground_executor().block_test(set).unwrap();
    cx.run_until_parked();
}

pub(in crate::tests) fn row_top(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    name: &str,
) -> f32 {
    cx.update_window(window, |_, window, _| {
        crate::ui_registry::find(window, &ElementId::Name(name.to_owned().into()))
            .map_or(f32::MAX, |element| f32::from(element.bounds.origin.y))
    })
    .unwrap()
}

pub(in crate::tests) fn install_ordered(data: &Path) {
    let root = data.join("order-plugin");
    std::fs::create_dir(&root).unwrap();
    std::fs::write(
        root.join("kagan.json"),
        r#"{
            "id": "dev.example.order",
            "name": "Order",
            "version": "1.0.0",
            "kagan": ">=0.27.0",
            "entry": "main.js",
            "instructions": "Order.",
            "powers": {},
            "settings": {
                "zeta": { "type": "boolean", "title": "Zeta", "default": true },
                "alpha": { "type": "string", "title": "Alpha", "default": "a" }
            }
        }"#,
    )
    .unwrap();
    std::fs::write(root.join("main.js"), "export default class Plugin {}\n").unwrap();
    insert_plugin(
        data,
        &plugin(
            "dev.example.order",
            root,
            json!({"powers": {}, "downloads": {}, "folders": {}}),
        ),
    );
}

pub(in crate::tests) const TIDE: &str = r##"{
  "name": "Tide",
  "light": {
    "bg": "#f2f2f2", "surface": "#e7eaf2", "raised": "#dae0ef", "ink": "#0f1c57",
    "muted": "#4c5775", "line": "#b4bdd3", "accent": "#1b2f86", "primaryForeground": "#f2f2f2",
    "working": "#1b2f86", "needs": "#755200", "failed": "#a32938", "idle": "#4c5775"
  },
  "dark": {
    "bg": "#0a1238", "surface": "#0f1c57", "raised": "#1b2f86", "ink": "#c5cde3",
    "muted": "#a4b2d6", "line": "#384b82", "accent": "#9bb5ff", "primaryForeground": "#0a1238",
    "working": "#9bb5ff", "needs": "#e8cf80", "failed": "#ffa1ad", "idle": "#a4b2d6"
  }
}"##;

#[gpui::test]
fn with_no_index_the_shipped_plugins_are_suggested(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, |_| {});
    open_settings(cx, window);
    click(cx, window, "settings-section-installed");
    assert!(shows(cx, window, "suggested-install-dev.kagan.canvas"));
    assert!(shows(cx, window, "suggested-install-dev.kagan.kanban"));
}

#[gpui::test]
fn an_installed_suggested_plugin_is_not_suggested_again(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, |data| {
        super::write_plugin(
            data,
            "canvas",
            &json!({
                "id": "dev.kagan.canvas",
                "name": "Canvas",
                "version": "1.0.0",
                "kagan": ">=0.27.0",
                "entry": "main.js",
                "instructions": "A test canvas.",
                "powers": {}
            }),
            "// @ts-check\nexport default class Plugin {}\n",
        );
    });
    cx.run_until_parked();
    open_settings(cx, window);
    click(cx, window, "settings-section-installed");
    assert!(!shows(cx, window, "suggested-install-dev.kagan.canvas"));
    assert!(shows(cx, window, "suggested-install-dev.kagan.kanban"));
}

#[gpui::test]
fn adding_an_index_hides_every_suggestion(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open_with_plugins_then(cx, |_| {});
    cx.run_until_parked();
    let index = data.path().join("team");
    std::fs::create_dir_all(index.join(".kagan")).unwrap();
    std::fs::write(
        index.join(".kagan/index.json"),
        r#"{"schemaVersion":1,"name":"team","plugins":[]}"#,
    )
    .unwrap();
    run_op(
        cx,
        Op::Plugin(PluginOp::Index {
            op: kg_domain::IndexOp::Add {
                location: index.display().to_string(),
            },
        }),
    );
    open_settings(cx, window);
    click(cx, window, "settings-section-installed");
    assert!(!shows(cx, window, "suggested-install-dev.kagan.kanban"));
}
