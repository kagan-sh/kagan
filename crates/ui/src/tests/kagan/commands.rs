use super::chord;
use crate::kagan::screen_read;
use crate::tests::kagan::open_settings;
use kg_core::Workspace;
use std::path::Path;

use gpui::{TestAppContext, px, size};
use kg_domain::{KeymapOp, Op, OpError, OpResult, PluginId, PluginOp, ProjectId};

use super::{
    add_project, click, draw_frame, grid_text, install_navigator, open_surface,
    open_with_plugins_then, plugin_log, pressed, run_op, run_shell, shows, wait_for_screen,
    wait_until,
};
use crate::tests::plugin::{command_plugin_source, insert_plugin, plugin, write_plugin};

#[gpui::test]
fn a_plugin_key_command_opens_a_thread_and_a_panel_and_runs(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open_with_plugins_then(cx, install_navigator);
    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    cx.run_until_parked();
    let first = crate::tests::kagan::seed_idle_thread(cx);
    let _second = crate::tests::kagan::seed_idle_thread(cx);
    click(cx, window, &format!("thread-{}", first.0));
    wait_until(cx, |cx| {
        cx.update(|cx| kagan.read(cx).shown_thread(cx)) == Some(first.clone())
    });
    open_surface(cx, &PluginId(NAVIGATOR.into()), "notes");
    wait_until(cx, |cx| {
        shows(cx, window, "panel-dev.kagan.navigator-notes-body")
    });
    click(cx, window, &format!("thread-{}", first.0));

    // The key is bound in the thread context, so it runs while a thread is on screen.
    cx.simulate_keystrokes(window, &pressed("secondary-alt-y"));
    wait_until(cx, |cx| {
        cx.update(|cx| kagan.read(cx).shown_thread(cx))
            .is_some_and(|shown| shown != first)
    });
    assert!(plugin_log(cx, "dev.kagan.navigator").contains("show ran"));
}

#[gpui::test]
fn a_plugin_command_gets_the_answer_when_its_panel_is_missing(cx: &mut TestAppContext) {
    let (_kagan, _window, _data) = open_with_plugins_then(cx, install_navigator);
    cx.run_until_parked();
    let host = cx.update(|cx| kg_plugins::PluginHost::global(cx));
    let plugin = PluginId("dev.kagan.navigator".into());
    let task = cx.update(|cx| {
        kg_plugins::PluginHost::dispatch_command(&host, &plugin, "probe", None, None, cx)
    });
    cx.foreground_executor().block_test(task).unwrap();
    cx.run_until_parked();
    assert!(
        plugin_log(cx, "dev.kagan.navigator").contains("probe refused"),
        "the plugin never got an answer"
    );
}

pub(in crate::tests) fn install_paster(data: &Path) {
    let root = data.join("plugins").join("paster");
    std::fs::create_dir_all(&root).unwrap();
    let manifest = serde_json::json!({
        "id": "dev.kagan.paster",
        "name": "Paster",
        "version": "1.0.0",
        "kagan": ">=0.27.0",
        "entry": "main.js",
        "instructions": "Pastes into a thread.",
        "powers": { "areas": ["threads"] },
        "commands": [
            { "id": "paste", "title": "Paste", "when": "thread" }
        ]
    });
    std::fs::write(root.join("kagan.json"), manifest.to_string()).unwrap();
    let source = command_plugin_source(
        "import { log, pasteIntoThread } from \"kagan/host\";\n",
        "",
        r#"  if (job.command === "paste") {
    await pasteIntoThread(job.threadId, "pasted-from-plugin");
    log("info", "paste ran");
    return null;
  }
  throw new Error(`Unknown command ${job.command}`);
"#,
    );
    std::fs::write(root.join("main.js"), source).unwrap();
    insert_plugin(
        data,
        &plugin(
            "dev.kagan.paster",
            dunce::canonicalize(root).unwrap(),
            serde_json::json!({
                "powers": { "areas": ["threads"] }, "folders": {}
            }),
        ),
    );
}

#[gpui::test]
fn paste_into_thread_puts_text_in_the_program(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open_with_plugins_then(cx, install_paster);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    wait_until(cx, |cx| {
        cx.update(|cx| kagan.read(cx).shown_thread(cx)) == Some(id.clone())
    });
    let host = cx.update(|cx| kg_plugins::PluginHost::global(cx));
    let plugin = PluginId("dev.kagan.paster".into());
    let task = cx.update(|cx| {
        kg_plugins::PluginHost::dispatch_command(
            &host,
            &plugin,
            "paste",
            Some(id.clone()),
            None,
            cx,
        )
    });
    cx.foreground_executor().block_test(task).unwrap();
    wait_for_screen(cx, &kagan, |cx| {
        grid_text(cx, &kagan).contains("pasted-from-plugin")
    });
    assert!(plugin_log(cx, "dev.kagan.paster").contains("paste ran"));
}

pub(in crate::tests) const NAVIGATOR: &str = "dev.kagan.navigator";

/// Runs one of the navigator's commands the way a call from outside a key does.
pub(in crate::tests) fn run_navigator(cx: &mut TestAppContext, command: &str) {
    let host = cx.update(|cx| kg_plugins::PluginHost::global(cx));
    let plugin = PluginId(NAVIGATOR.into());
    let task = cx.update(|cx| {
        kg_plugins::PluginHost::dispatch_command(&host, &plugin, command, None, None, cx)
    });
    cx.foreground_executor().block_test(task).unwrap();
    cx.run_until_parked();
}

#[gpui::test]
fn a_plugin_key_that_a_window_shortcut_takes_is_not_bound(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open_with_plugins_then(cx, install_navigator);
    cx.run_until_parked();
    // The plugin's clash key is New Thread's default, so New Thread runs and the plugin is told why.
    cx.simulate_keystrokes(window, &chord("NewThread"));
    cx.run_until_parked();
    assert_eq!(
        cx.update(|cx| screen_read::start_project(kagan.read(cx))),
        Some(ProjectId("prj_kagan".into()))
    );
    let log = plugin_log(cx, NAVIGATOR);
    assert!(!log.contains("clash ran"), "{log}");
    assert!(
        log.contains(&format!(
            "command clash is not bound to {}",
            crate::keys::parse_key(&chord("NewThread"))
                .unwrap()
                .unparse(crate::keys::host_os())
        )),
        "{log}"
    );
}

/// Windows reads a run-time key through the keyboard layout, unlike the window's own keys.
#[cfg(windows)]
#[gpui::test]
fn on_windows_a_plugin_key_that_bigger_takes_is_not_bound(cx: &mut TestAppContext) {
    let plugin_id = "dev.kagan.grow";
    let (_kagan, _window, _data) = open_with_plugins_then(cx, |data| {
        let root = data.join("grow");
        std::fs::create_dir_all(&root).unwrap();
        let manifest = serde_json::json!({
            "id": plugin_id, "name": "Grow", "version": "1.0.0", "kagan": ">=0.27.0",
            "entry": "main.js", "instructions": "Clashes with Bigger.", "powers": {},
            "commands": [{ "id": "grow", "title": "Grow", "key": chord("Bigger"), "when": "always" }]
        });
        std::fs::write(root.join("kagan.json"), manifest.to_string()).unwrap();
        std::fs::write(root.join("main.js"), "// @ts-check\n").unwrap();
        insert_plugin(
            data,
            &plugin(
                plugin_id,
                root,
                serde_json::json!({"powers": {}, "downloads": {}, "folders": {}}),
            ),
        );
    });
    cx.run_until_parked();
    let log = plugin_log(cx, plugin_id);
    assert!(log.contains("command grow is not bound to"), "{log}");
    assert!(log.contains("takes that key"), "{log}");
}

#[gpui::test]
fn plugin_keys_follow_a_reload_and_a_changed_window_shortcut(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open_with_plugins_then(cx, install_navigator);
    cx.run_until_parked();
    let thread = crate::tests::kagan::seed_idle_thread(cx);
    run_op(
        cx,
        Op::Plugin(PluginOp::Reload {
            id: PluginId(NAVIGATOR.into()),
            thread_id: Some(thread),
        }),
    );
    cx.simulate_keystrokes(window, &chord("NewThread"));
    cx.run_until_parked();
    assert!(
        !plugin_log(cx, NAVIGATOR).contains("clash ran"),
        "reload kept the window's key"
    );

    // New Thread moves off its old key, and frees it for the plugin.
    let set = cx.update(|cx| {
        Workspace::dispatch(
            Op::Keymap(KeymapOp::Set {
                action: "NewThread".into(),
                key: "f4".into(),
                reset: false,
                replace: false,
            }),
            cx,
        )
    });
    cx.foreground_executor().block_test(set).unwrap();
    cx.run_until_parked();
    cx.simulate_keystrokes(window, "f4");
    cx.run_until_parked();
    assert_eq!(
        cx.update(|cx| screen_read::start_project(kagan.read(cx))),
        Some(ProjectId("prj_kagan".into()))
    );

    // The key New Thread gave up is the plugin's now.
    cx.simulate_keystrokes(window, &chord("NewThread"));
    wait_until(cx, |cx| plugin_log(cx, NAVIGATOR).contains("clash ran"));
}

#[gpui::test]
fn a_plugin_panel_opens_from_a_closed_sidebar_without_any_key(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open_with_plugins_then(cx, install_navigator);
    cx.run_until_parked();
    if cx.update(|cx| kagan.read(cx).left_open()) {
        click(cx, window, "left-sidebar-toggle");
    }
    wait_until(cx, |cx| !cx.update(|cx| kagan.read(cx).left_open()));
    assert!(!shows(cx, window, "panel-dev.kagan.navigator-notes-body"));

    run_navigator(cx, "panel");
    wait_until(cx, |cx| {
        shows(cx, window, "panel-dev.kagan.navigator-notes-body")
    });
    assert!(cx.update(|cx| kagan.read(cx).left_open()));
    assert!(plugin_log(cx, NAVIGATOR).contains("panel ran"));
}

#[gpui::test]
fn a_plugin_panel_leaves_settings_and_is_on_screen_when_its_call_returns(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_navigator);
    cx.run_until_parked();
    open_settings(cx, window);
    assert!(shows(cx, window, "settings-page"));

    run_navigator(cx, "panel");
    assert!(
        !shows(cx, window, "settings-page"),
        "settings still covers the panel"
    );
    assert!(shows(cx, window, "panel-dev.kagan.navigator-notes-body"));
    assert!(plugin_log(cx, NAVIGATOR).contains("panel ran"));
}

#[gpui::test]
fn a_command_list_hides_a_web_panel_without_evicting_it(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_navigator);
    cx.run_until_parked();
    run_navigator(cx, "panel");
    let plugin = PluginId(NAVIGATOR.into());
    let slot = "panel-dev.kagan.navigator-notes";
    cx.update(|cx| crate::kagan::testing_page(&plugin, "notes", "ui/notes.html", slot, true, cx));
    draw_frame(cx, window);
    let shown = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            crate::kagan::web_panel::testing_pages(cx)
                .into_iter()
                .find(|page| page.slot == slot)
                .map(|page| page.shown)
        })
    };
    assert_eq!(shown(cx), Some(Some(true)));

    cx.simulate_keystrokes(window, &chord("SearchThreads"));
    wait_until(cx, |cx| shows(cx, window, "command-list"));
    draw_frame(cx, window);
    assert_eq!(
        shown(cx),
        Some(Some(false)),
        "the web panel paints over the command list"
    );
    assert!(
        cx.update(|cx| crate::kagan::page_held(slot, cx)),
        "the web panel was evicted"
    );

    cx.simulate_keystrokes(window, "escape");
    wait_until(cx, |cx| !shows(cx, window, "command-list"));
    draw_frame(cx, window);
    assert_eq!(
        shown(cx),
        Some(Some(true)),
        "the web panel was not restored"
    );
}

const CAP: &str = "dev.test.web-cap";

fn install_cap(data: &Path) {
    let panels: Vec<_> = (0..5)
        .map(|index| {
            serde_json::json!({
                "id": format!("p{index}"),
                "title": format!("Panel {index}"),
                "web": format!("ui/p{index}.html"),
                "placement": "right"
            })
        })
        .collect();
    let manifest = serde_json::json!({
        "id": CAP,
        "name": "Cap",
        "version": "1.0.0",
        "kagan": ">=0.27.0",
        "entry": "main.js",
        "instructions": "Right panels for the live-page cap.",
        "powers": {},
        "ui": { "panels": panels }
    });
    let ui = data.join("cap").join("ui");
    std::fs::create_dir_all(&ui).unwrap();
    for index in 0..5 {
        std::fs::write(ui.join(format!("p{index}.html")), "<p>panel</p>").unwrap();
    }
    write_plugin(data, "cap", &manifest, "// @ts-check\n");
}

#[gpui::test]
fn a_command_list_does_not_evict_five_live_panels(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_cap);
    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    cx.run_until_parked();
    let plugin = PluginId(CAP.into());
    let loaded = cx.update(|cx| {
        kg_plugins::PluginHost::global(cx).update(cx, |host, cx| host.load_plugin(&plugin, cx))
    });
    cx.foreground_executor().block_test(loaded).unwrap();
    cx.run_until_parked();
    for index in 0..5 {
        let id = format!("p{index}");
        open_surface(cx, &plugin, &id);
        wait_until(cx, |cx| {
            shows(cx, window, &format!("panel-{CAP}-{id}-body"))
        });
    }

    cx.simulate_keystrokes(window, &chord("SearchThreads"));
    wait_until(cx, |cx| shows(cx, window, "command-list"));
    for index in 0..5 {
        let panel = format!("p{index}");
        let slot = format!("panel-{CAP}-{panel}");
        cx.update(|cx| {
            crate::kagan::testing_page(
                &plugin,
                &panel,
                &format!("ui/{panel}.html"),
                &slot,
                true,
                cx,
            );
        });
    }
    draw_frame(cx, window);
    assert_eq!(
        cx.update(|cx| crate::kagan::web_panel::testing_pages(cx).len()),
        5,
        "the overlay evicted a live panel"
    );
    for index in 0..5 {
        let slot = format!("panel-{CAP}-p{index}");
        assert!(
            cx.update(|cx| crate::kagan::page_held(&slot, cx)),
            "{slot} was evicted while the command list covered the window"
        );
    }
}

#[gpui::test]
fn the_project_key_is_off_while_settings_covers_the_window(cx: &mut TestAppContext) {
    let (kagan, window, data) = open_with_plugins_then(cx, install_navigator);
    cx.run_until_parked();
    let folder = data.path().join("plain");
    std::fs::create_dir_all(&folder).unwrap();
    let project = add_project(cx, &folder);
    click(cx, window, &format!("project-new-{}", project.id.0));
    wait_until(cx, |cx| {
        cx.update(|cx| screen_read::start_project(kagan.read(cx))) == Some(project.id.clone())
    });
    let runs = |cx: &mut TestAppContext| plugin_log(cx, NAVIGATOR).matches("project ran").count();

    cx.simulate_keystrokes(window, &pressed("secondary-alt-t"));
    wait_until(cx, |cx| runs(cx) == 1);

    open_settings(cx, window);
    cx.run_until_parked();
    cx.simulate_keystrokes(window, &pressed("secondary-alt-t"));
    cx.run_until_parked();
    assert_eq!(
        runs(cx),
        1,
        "the project key ran while settings covered the window"
    );

    click(cx, window, "settings-close");
    cx.run_until_parked();
    cx.simulate_keystrokes(window, &pressed("secondary-alt-t"));
    wait_until(cx, |cx| runs(cx) == 2);
}

#[gpui::test]
fn a_plugin_sequence_that_starts_with_a_window_shortcut_is_not_bound(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open_with_plugins_then(cx, install_navigator);
    cx.run_until_parked();
    let log = plugin_log(cx, NAVIGATOR);
    assert!(log.contains("command chord is not bound to"), "{log}");

    // The first key of the refused sequence is New Thread, which runs on its own.
    cx.simulate_keystrokes(window, &chord("NewThread"));
    cx.run_until_parked();
    assert_eq!(
        cx.update(|cx| screen_read::start_project(kagan.read(cx))),
        Some(ProjectId("prj_kagan".into()))
    );
    assert!(!plugin_log(cx, NAVIGATOR).contains("chord ran"));
}

#[gpui::test]
fn a_saved_shortcut_cannot_take_the_start_of_a_plugin_sequence(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open_with_plugins_then(cx, install_navigator);
    cx.run_until_parked();
    assert!(!plugin_log(cx, NAVIGATOR).contains("command prefixed is not bound"));

    let set = cx.update(|cx| {
        Workspace::dispatch(
            Op::Keymap(KeymapOp::Set {
                action: "NewThread".into(),
                key: pressed("secondary-alt-z"),
                reset: false,
                replace: false,
            }),
            cx,
        )
    });
    let refused = cx.foreground_executor().block_test(set).unwrap_err();
    assert!(
        matches!(refused, kg_domain::OpError::Conflict(ref owner) if owner == &format!("{NAVIGATOR}:prefixed")),
        "{refused}"
    );
    cx.run_until_parked();
    assert!(!plugin_log(cx, NAVIGATOR).contains("command prefixed is not bound"));

    // The plugin keeps its sequence; the window did not take its first key.
    cx.simulate_keystrokes(window, &format!("{} z", pressed("secondary-alt-z")));
    cx.run_until_parked();
    assert_eq!(
        cx.update(|cx| screen_read::start_project(kagan.read(cx))),
        None
    );
    assert!(plugin_log(cx, NAVIGATOR).contains("prefixed ran"));
}

#[gpui::test]
fn a_saved_plugin_key_is_refused_where_the_window_refuses_it(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_navigator);
    cx.run_until_parked();
    let set = |cx: &mut TestAppContext, command: &str, key: &str| {
        let task = cx.update(|cx| {
            Workspace::dispatch(
                Op::Keymap(KeymapOp::Set {
                    action: format!("{NAVIGATOR}:{command}"),
                    key: key.into(),
                    reset: false,
                    replace: false,
                }),
                cx,
            )
        });
        cx.foreground_executor().block_test(task)
    };
    // A key that starts with New Thread's key is refused.
    assert_eq!(
        set(cx, "panel", &format!("{} x", chord("NewThread"))),
        Err(OpError::Conflict("NewThread".into()))
    );
    // A key that overlaps another plugin command is refused until that command's key is removed.
    assert_eq!(
        set(cx, "panel", "secondary-alt-z z"),
        Err(OpError::Conflict(format!("{NAVIGATOR}:prefixed")))
    );
    run_op(
        cx,
        Op::Keymap(KeymapOp::Remove {
            action: format!("{NAVIGATOR}:prefixed"),
        }),
    );
    assert_eq!(
        set(cx, "panel", "secondary-alt-z"),
        Ok(OpResult::Setting(serde_json::json!({ "ok": true })))
    );
    cx.run_until_parked();

    // The window follows the saved binding: the key runs panel, and prefixed lost its key.
    cx.simulate_keystrokes(window, &pressed("secondary-alt-z"));
    wait_until(cx, |cx| plugin_log(cx, NAVIGATOR).contains("\"panel ran\""));
    assert!(!plugin_log(cx, NAVIGATOR).contains("prefixed ran"));
}
