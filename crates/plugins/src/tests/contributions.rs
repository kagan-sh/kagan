use super::TestContext as TestAppContext;
use kg_domain::PluginOp;
use serde_json::{Value, json};

use super::{
    check_plugin, installed_at, open, plugin_dir, plugin_op, read_manifest, sample_manifest,
    write_plugin,
};

#[test]
fn an_active_plugin_is_listed_for_the_window() {
    TestAppContext::run(|cx| {
        let dir = plugin_dir();
        write_plugin(dir.path(), &sample_manifest());
        open(cx, &[installed_at(dir.path())]);
        let listed = cx.update(|cx| crate::contributions(cx)).unwrap();
        let ids: Vec<&str> = listed.iter().map(|(id, _)| id.0.as_str()).collect();
        assert_eq!(ids, [super::ID]);
    });
}

#[test]
fn check_does_not_run_plugin_code() {
    let plugin = plugin_dir();
    let marker = plugin.path().join("ran.txt");
    let script = format!(
        "// @ts-check\nconst marker = {};\n",
        serde_json::to_string(&marker.display().to_string()).unwrap()
    );
    std::fs::write(plugin.path().join("main.js"), script).unwrap();
    check_plugin(plugin.path()).unwrap();
    assert!(!marker.exists());
}

#[test]
fn a_manifest_for_a_spot_kagan_does_not_draw_is_refused() {
    let plugin = plugin_dir();
    let refused = |declared: Value, message: &str| {
        write_plugin(plugin.path(), &declared);
        let error = read_manifest(plugin.path()).unwrap_err().to_string();
        assert!(error.contains(message), "{error}");
    };
    for spot in [
        "toolbar",
        "status-bar",
        "sidebar-footer",
        "overlay",
        "settings",
    ] {
        let mut declared = sample_manifest();
        declared["ui"][spot] = json!([{ "id": "item", "title": "Item" }]);
        refused(declared, "unknown field");
    }
    let mut declared = sample_manifest();
    declared["ui"]["panels"] = json!([{
        "id": "notes",
        "title": "Notes",
        "web": "ui/notes.html",
        "placement": "left",
        "view": "Notes"
    }]);
    refused(declared, "unknown field");

    std::fs::create_dir_all(plugin.path().join("ui")).unwrap();
    std::fs::write(plugin.path().join("ui/notes.html"), "<p>notes</p>").unwrap();
    for placement in ["left", "right", "center", "footer"] {
        let mut declared = sample_manifest();
        declared["ui"]["panels"] = json!([{
            "id": "notes",
            "title": "Notes",
            "web": "ui/notes.html",
            "placement": placement
        }]);
        write_plugin(plugin.path(), &declared);
        assert!(read_manifest(plugin.path()).is_ok(), "{placement}");
    }
    let mut declared = sample_manifest();
    declared["ui"]["panels"] = json!([{
        "id": "notes",
        "title": "Notes",
        "web": "ui/notes.html",
        "placement": "bottom"
    }]);
    refused(declared, "unknown variant `bottom`");
    let mut declared = sample_manifest();
    declared["ui"]["panels"] = json!([{
        "id": "notes",
        "title": "Notes",
        "web": "ui/notes.html",
        "placement": "left",
        "store": true,
        "replaces": "threads"
    }]);
    write_plugin(plugin.path(), &declared);
    assert!(read_manifest(plugin.path()).is_ok());
    let mut legacy_clip = sample_manifest();
    legacy_clip["powers"]["clipboard"] = json!({ "read": false, "write": true });
    write_plugin(plugin.path(), &legacy_clip);
    assert!(read_manifest(plugin.path()).is_ok());
}

#[test]
fn a_header_command_needs_when_thread() {
    let plugin = plugin_dir();
    let mut declared = sample_manifest();
    declared["commands"] = json!([{ "id": "hand", "title": "Hand off", "header": true }]);
    write_plugin(plugin.path(), &declared);
    let error = read_manifest(plugin.path()).unwrap_err().to_string();
    assert!(
        error.contains("a header command needs when thread"),
        "{error}"
    );
    declared["commands"] =
        json!([{ "id": "hand", "title": "Hand off", "when": "thread", "header": true }]);
    write_plugin(plugin.path(), &declared);
    assert!(read_manifest(plugin.path()).is_ok());
}

#[test]
fn a_prompt_command_needs_when_thread_and_at_most_four() {
    let plugin = plugin_dir();
    let mut declared = sample_manifest();
    declared["commands"] = json!([{ "id": "improve", "title": "Improve", "prompt": true }]);
    write_plugin(plugin.path(), &declared);
    let error = read_manifest(plugin.path()).unwrap_err().to_string();
    assert!(
        error.contains("a prompt command needs when thread"),
        "{error}"
    );

    let four = |count: usize| {
        (0..count)
            .map(|ix| json!({ "id": format!("improve{ix}"), "title": "Improve", "when": "thread", "prompt": true }))
            .collect::<Vec<_>>()
    };
    declared["commands"] = json!(four(4));
    write_plugin(plugin.path(), &declared);
    assert!(read_manifest(plugin.path()).is_ok());
    declared["commands"] = json!(four(5));
    write_plugin(plugin.path(), &declared);
    let error = read_manifest(plugin.path()).unwrap_err().to_string();
    assert!(error.contains("at most 4 prompt commands"), "{error}");
}

#[test]
fn ui_manifest_rejects_unknown_spots_and_duplicate_panels() {
    let plugin = plugin_dir();
    std::fs::create_dir_all(plugin.path().join("ui")).unwrap();
    std::fs::write(plugin.path().join("ui/a.html"), "<p>a</p>").unwrap();
    for ui in [
        json!({"unknown": "View"}),
        json!({"panels": [
            {"id":"same","title":"A","web":"ui/a.html","placement":"left"},
            {"id":"same","title":"B","web":"ui/a.html","placement":"right"}
        ]}),
    ] {
        let mut declared = sample_manifest();
        declared["ui"] = ui;
        write_plugin(plugin.path(), &declared);
        assert!(read_manifest(plugin.path()).is_err());
    }
}

#[test]
fn a_web_panel_must_name_a_plain_html_file_inside_the_plugin() {
    let plugin = plugin_dir();
    std::fs::create_dir_all(plugin.path().join("ui")).unwrap();
    std::fs::write(plugin.path().join("ui/index.html"), "<p>hi</p>").unwrap();
    for web in [
        "../index.html",
        "/index.html",
        "ui\\index.html",
        "ui//index.html",
        "ui/__KAGAN/index.html",
        "ui/index.txt",
        "",
    ] {
        let mut declared = sample_manifest();
        declared["ui"] = json!({"panels": [{"id":"p","title":"P","web":web,"placement":"right"}]});
        write_plugin(plugin.path(), &declared);
        let error = read_manifest(plugin.path()).unwrap_err().to_string();
        assert!(
            error.contains("must be an .html file inside the plugin"),
            "{web:?}: {error}"
        );
    }
    let mut declared = sample_manifest();
    declared["ui"] =
        json!({"panels": [{"id":"p","title":"P","web":"ui/index.html","placement":"right"}]});
    write_plugin(plugin.path(), &declared);
    read_manifest(plugin.path()).unwrap();
}

#[test]
fn a_status_item_is_one_titled_line() {
    let plugin = plugin_dir();
    let mut declared = sample_manifest();
    declared["ui"]["status"] = json!({ "title": "Usage" });
    write_plugin(plugin.path(), &declared);
    let read = read_manifest(plugin.path()).unwrap();
    assert_eq!(
        read.ui.status.as_ref().map(|status| status.title.as_str()),
        Some("Usage")
    );
    for status in [
        json!({}),
        json!({ "title": "" }),
        json!({ "title": "   " }),
        json!({ "title": "x".repeat(41) }),
        json!({ "title": "a\nb" }),
        json!({ "title": "a\u{202E}b" }),
        json!({ "title": "Usage", "view": "Usage" }),
    ] {
        declared["ui"]["status"] = status.clone();
        write_plugin(plugin.path(), &declared);
        assert!(read_manifest(plugin.path()).is_err(), "accepted {status}");
    }
}

#[test]
fn removed_ui_fields_are_refused() {
    let plugin = plugin_dir();
    for ui in [
        json!({ "file-opener": { "extensions": [".rs"], "job": "open" } }),
        json!({ "status-bar": [{}] }),
        json!({ "thread-list": "Board" }),
    ] {
        let mut declared = sample_manifest();
        declared["ui"] = ui;
        write_plugin(plugin.path(), &declared);
        let error = read_manifest(plugin.path()).unwrap_err().to_string();
        assert!(error.contains("unknown field"), "{error}");
    }
}

#[test]
fn check_reports_a_web_page_with_a_form() {
    TestAppContext::run(|cx| {
        let plugin = plugin_dir();
        std::fs::create_dir_all(plugin.path().join("ui")).unwrap();
        std::fs::write(plugin.path().join("ui/index.html"), "<form></form>").unwrap();
        let mut declared = sample_manifest();
        declared["ui"] =
            json!({"panels": [{"id":"p","title":"P","web":"ui/index.html","placement":"right"}]});
        write_plugin(plugin.path(), &declared);
        open(cx, &[]);
        let task = plugin_op(
            cx,
            PluginOp::Check {
                path: plugin.path().to_path_buf(),
            },
        );
        let result = cx.foreground_executor().block_test(task).unwrap();
        let kg_domain::OpResult::Warnings(warnings) = result else {
            panic!("warnings")
        };
        assert!(warnings[0].contains("<form"), "{warnings:?}");
    });
}
