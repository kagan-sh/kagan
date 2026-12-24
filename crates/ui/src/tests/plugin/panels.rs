use std::path::Path;

use gpui::{AnyWindowHandle, AppContext as _, ElementId, TestAppContext, px, size};
use kg_core::Workspace;
use kg_domain::{Op, OpError, OpResult, PluginId, PluginOp, SurfaceOp, UI_PERSON_ONLY, UiOp};
use kg_plugins::PluginHost;
use serde_json::json;

use crate::tests::kagan::{
    PAGE, PAGE_FRAME, approval_answer, approvals_waiting, ask_delete_plugin, click,
    install_navigator, install_page, open, open_manage_plugins, open_preview_with_plugins_then,
    open_settings, open_with_plugins_then, present, press_key, shows, ui, value_of, wait_until,
};
use crate::tests::plugin::install_plugin;
use crate::tests::plugin::surfaces::{manifest, web_panel_shown, write_plugin};

const BROKEN: &str = "panel-dev.test.broken-hello";
const WEB_SOURCE: &str = "// @ts-check\n";
const BROKEN_SOURCE: &str = "// @ts-check\nthrow new Error(\"boom in load\");\n";

/// Whether `kg ui` reports an element as disabled.
pub(crate) fn disabled_of(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    name: &str,
) -> Option<bool> {
    cx.update_window(window, |_, window, _| {
        crate::ui_registry::find(window, &ElementId::Name(name.to_owned().into()))
            .and_then(|element| element.disabled)
    })
    .unwrap()
}

fn install_hello(data: &Path, folder: &str, id: &str, entry: &str) {
    let root = data.join(folder);
    std::fs::create_dir_all(root.join("ui")).unwrap();
    std::fs::write(root.join("ui/index.html"), "<p>hello</p>").unwrap();
    let manifest = manifest(
        id,
        folder,
        json!([{"id": "hello", "title": "Hello", "web": "ui/index.html", "placement": "left"}]),
        false,
    );
    write_plugin(data, folder, &manifest, entry);
}

fn install_frame(data: &Path) {
    install_hello(data, "frame", "dev.test.frame", WEB_SOURCE);
}

fn install_broken(data: &Path) {
    install_hello(data, "broken", "dev.test.broken", BROKEN_SOURCE);
}

fn open_tool(cx: &mut TestAppContext, plugin: &str) {
    let task = cx.update(|cx| {
        Workspace::dispatch(
            Op::Surface(SurfaceOp::Open {
                plugin: PluginId(plugin.into()),
                id: "hello".into(),
            }),
            cx,
        )
    });
    cx.foreground_executor().block_test(task).unwrap();
    cx.run_until_parked();
}

fn show_questions(cx: &mut TestAppContext, window: AnyWindowHandle) {
    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    cx.run_until_parked();
    if !shows(cx, window, "needs-you") {
        click(cx, window, "right-sidebar-toggle");
    }
}

fn run_op(cx: &mut TestAppContext, op: Op) -> OpResult {
    let task = cx.update(|cx| Workspace::dispatch(op, cx));
    cx.foreground_executor().block_test(task).unwrap()
}

fn plugin_log(cx: &mut TestAppContext, id: &str) -> String {
    match run_op(
        cx,
        Op::Plugin(PluginOp::Logs {
            id: PluginId(id.into()),
            follow: false,
            after: None,
        }),
    ) {
        OpResult::Logs { text, .. } => text,
        other => panic!("{other:?}"),
    }
}

/// The height the window drew for a named element, in points.
fn height_of(cx: &mut TestAppContext, window: AnyWindowHandle, name: &str) -> f32 {
    cx.update_window(window, |_, window, _| {
        crate::ui_registry::find(window, &ElementId::Name(name.to_owned().into()))
            .map_or(0., |element| f32::from(element.bounds.size.height))
    })
    .unwrap()
}

#[gpui::test]
fn a_plugin_panel_sits_below_the_threads_and_its_button_works(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_preview_with_plugins_then(cx, install_frame);
    cx.run_until_parked();
    open_tool(cx, "dev.test.frame");
    wait_until(cx, |cx| {
        web_panel_shown(cx, window, "dev.test.frame", "hello")
    });
    let height = height_of(cx, window, "plugin-tool-body");
    assert!(height > 200., "the panel is {height} points tall");
    let column = bounds_of(cx, window, "plugin-tool-body").expect("the tool column");
    let body = bounds_of(cx, window, "panel-dev.test.frame-hello-body").expect("the web tool body");
    assert!(
        body[2] > column[2] - 48. && body[3] > column[3] - 48.,
        "the web tool body {body:?} does not fill its sidebar column {column:?}"
    );
    let plugin = PluginId("dev.test.frame".into());
    let slot = "panel-dev.test.frame-hello";
    let page = crate::kagan::web_panel::fake_page("dev.test.frame", "hello");
    page.controls(vec![crate::kagan::web_panel::FakeControl::new(
        "button", "Count 0",
    )]);
    cx.update(|cx| crate::kagan::testing_page(&plugin, "hello", "ui/index.html", slot, true, cx));
    cx.update_window(window, |_, window, cx| {
        crate::ui_dispatch::render_frame(window, cx);
    })
    .unwrap();
    let node = crate::kagan::web_panel::frame::node_id(slot);
    assert_eq!(
        run_op(
            cx,
            Op::Ui(UiOp::Click {
                element_id: format!("{node}/1"),
                within: None,
                window: 0,
            }),
        ),
        OpResult::Done
    );
    assert_eq!(page.clicked(), vec![1]);
    assert!(
        web_panel_shown(cx, window, "dev.test.frame", "hello"),
        "the panel is still on screen after a click"
    );
}

#[gpui::test]
fn a_panel_that_fails_to_draw_says_so_and_its_failure_reaches_status_and_the_log(
    cx: &mut TestAppContext,
) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_broken);
    cx.run_until_parked();
    open_tool(cx, "dev.test.broken");

    let reload = format!("{BROKEN}-reload");
    wait_until(cx, |cx| shows(cx, window, &reload));
    for action in ["logs", "disable", "details"] {
        assert!(shows(cx, window, &format!("{BROKEN}-{action}")), "{action}");
    }

    wait_until(cx, |cx| {
        plugin_log(cx, "dev.test.broken").contains("boom in load")
    });
    let status = run_op(
        cx,
        Op::Status {
            thread_id: None,
            project_id: None,
            environment_id: None,
        },
    );
    let OpResult::Status { warnings, .. } = status else {
        panic!("status returned no warnings");
    };
    assert!(
        warnings
            .iter()
            .any(|warning| warning.contains("boom in load")),
        "{warnings:?}"
    );

    // Details open the stack trace behind the card.
    click(cx, window, &format!("{BROKEN}-details"));
    cx.run_until_parked();
    assert!(shows(cx, window, &format!("{BROKEN}-details")));
}

#[gpui::test]
fn manage_plugins_opens_the_installed_page(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_frame);
    cx.run_until_parked();
    open_manage_plugins(cx, window);
    cx.run_until_parked();
    assert!(shows(cx, window, "settings-page"));
    assert!(shows(cx, window, "settings-group-installed"));
    assert!(shows(cx, window, "plugin-install-open"));
}

/// The bounds `kg ui` reports for an element: x, y, width and height, in points.
fn bounds_of(cx: &mut TestAppContext, window: AnyWindowHandle, name: &str) -> Option<[f32; 4]> {
    cx.update_window(window, |_, window, _| {
        crate::ui_registry::find(window, &ElementId::Name(name.to_owned().into())).map(|element| {
            let bounds = element.bounds;
            [
                f32::from(bounds.origin.x),
                f32::from(bounds.origin.y),
                f32::from(bounds.size.width),
                f32::from(bounds.size.height),
            ]
        })
    })
    .unwrap()
}

/// Whether `inner` lies inside `outer`, edge to edge.
fn inside(inner: [f32; 4], outer: [f32; 4]) -> bool {
    inner[0] >= outer[0]
        && inner[1] >= outer[1]
        && inner[0] + inner[2] <= outer[0] + outer[2] + 0.5
        && inner[1] + inner[3] <= outer[1] + outer[3] + 0.5
}

#[gpui::test]
fn a_page_button_sits_inside_its_page(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_page);
    cx.run_until_parked();
    let task = cx.update(|cx| {
        Workspace::dispatch(
            Op::Surface(SurfaceOp::Open {
                plugin: PluginId(PAGE.into()),
                id: "page".into(),
            }),
            cx,
        )
    });
    cx.foreground_executor().block_test(task).unwrap();
    wait_until(cx, |cx| web_panel_shown(cx, window, PAGE, "page"));

    let frame = bounds_of(cx, window, "surface-page").expect("the page is drawn");
    let body =
        bounds_of(cx, window, &format!("panel-{PAGE}-page-body")).expect("the page body is drawn");
    assert!(body[2] > 0. && body[3] > 0.);
    assert!(
        inside(body, frame),
        "page body {body:?} is outside the page {frame:?}"
    );
    assert!(!shows(cx, window, PAGE_FRAME));
}

#[gpui::test]
fn every_recovery_control_stays_inside_the_narrowest_sidebar(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_broken);
    cx.run_until_parked();
    set_preference(cx, "main.left-width", json!(240.));
    cx.simulate_window_resize(window, size(px(1200.), px(800.)));
    cx.run_until_parked();
    open_tool(cx, "dev.test.broken");
    wait_until(cx, |cx| shows(cx, window, &format!("{BROKEN}-details")));
    click(cx, window, &format!("{BROKEN}-details"));
    cx.run_until_parked();

    let frame = bounds_of(cx, window, "sidebar-pane").expect("the sidebar is drawn");
    for action in ["reload", "logs", "disable", "details"] {
        let button = bounds_of(cx, window, &format!("{BROKEN}-{action}"))
            .unwrap_or_else(|| panic!("{action} is drawn"));
        assert!(
            inside(button, frame),
            "{action} {button:?} is outside {frame:?}"
        );
    }
}

#[gpui::test]
fn the_error_cards_logs_button_shows_that_plugins_log(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_broken);
    cx.run_until_parked();
    open_tool(cx, "dev.test.broken");
    wait_until(cx, |cx| shows(cx, window, &format!("{BROKEN}-logs")));
    wait_until(cx, |cx| {
        plugin_log(cx, "dev.test.broken").contains("boom in load")
    });

    click(cx, window, &format!("{BROKEN}-logs"));
    cx.run_until_parked();
    assert!(shows(cx, window, "settings-group-installed"));
    wait_until(cx, |cx| {
        value_of(cx, window, "plugin-log-dev.test.broken")
            .is_some_and(|text| text.contains("boom in load"))
    });
}

#[gpui::test]
fn space_answers_an_approval_as_a_person_and_synthetic_space_is_refused(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let asked = ask_delete_plugin(cx);
    cx.run_until_parked();
    let name = approval_answer(cx);

    // kg ui input is not a person: Space on the focused answer is refused.
    let mut refused = false;
    for _ in 0..40 {
        cx.simulate_keystrokes(window, "tab");
        cx.run_until_parked();
        if !(shows(cx, window, &name) && focused_of_name(cx, window, &name)) {
            continue;
        }
        let keyed = ui(
            cx,
            UiOp::Key {
                keystroke: "space".into(),
                window: 0,
            },
        );
        refused = matches!(keyed, Err(OpError::Invalid(ref message)) if message == UI_PERSON_ONLY);
        break;
    }
    assert!(refused, "synthetic Space reached the approval");
    assert_eq!(approvals_waiting(cx), 1);

    // A person's Space on the focused answer answers it.
    cx.simulate_keystrokes(window, "space");
    cx.run_until_parked();
    assert_eq!(cx.foreground_executor().block_test(asked).unwrap(), "yes");
    assert_eq!(approvals_waiting(cx), 0);
}

fn focused_of_name(cx: &mut TestAppContext, window: AnyWindowHandle, name: &str) -> bool {
    cx.update_window(window, |_, window, _| {
        crate::ui_registry::find(window, &ElementId::Name(name.to_owned().into()))
            .and_then(|element| element.focused)
            == Some(true)
    })
    .unwrap()
}

#[gpui::test]
fn the_install_form_is_disabled_while_an_install_runs_and_follows_the_host(
    cx: &mut TestAppContext,
) {
    let (_kagan, window, data) = open_with_plugins_then(cx, |_| {});
    cx.run_until_parked();
    let folder = data.path().join("waiting");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(
        folder.join("kagan.json"),
        json!({
            "id": "dev.test.waiting", "name": "Waiting", "version": "1.0.0",
            "kagan": ">=0.27.0", "entry": "main.js", "instructions": "Waits.", "powers": {"clipboard": {"write": true}}
        })
        .to_string(),
    )
    .unwrap();
    std::fs::write(folder.join("main.js"), WEB_SOURCE).unwrap();
    open_settings(cx, window);
    click(cx, window, "settings-section-installed");
    click(cx, window, "plugin-install-open");
    cx.run_until_parked();

    let install = install_plugin(cx, &folder.display().to_string());
    wait_until(cx, |cx| approvals_waiting(cx) == 1);
    assert!(!shows(cx, window, "plugin-install"));
    assert!(!shows(cx, window, "plugin-source"));
    click(cx, window, "setting-row-install-waiting");
    assert!(shows(cx, window, "setting-row-install-waiting"));

    // The window learns the install ended from the host alone: no other click is needed.
    let approval = cx.update(|cx| {
        Workspace::global(cx)
            .read(cx)
            .approvals()
            .next()
            .expect("approval")
            .id
            .clone()
    });
    let declined = cx.update(|cx| Workspace::answer_standalone(approval, "decline".into(), cx));
    cx.foreground_executor().block_test(declined).unwrap();
    cx.foreground_executor().block_test(install).unwrap_err();
    cx.run_until_parked();
    assert_eq!(disabled_of(cx, window, "plugin-install"), Some(false));
    assert_eq!(disabled_of(cx, window, "plugin-source"), Some(false));
}

fn focus_plugin_row(cx: &mut TestAppContext, window: AnyWindowHandle, row: &str) {
    let mut focused = false;
    for _ in 0..100 {
        cx.simulate_keystrokes(window, "tab");
        cx.run_until_parked();
        if focused_of_name(cx, window, row) {
            focused = true;
            break;
        }
    }
    assert!(focused, "the plugin row takes focus");
}

#[gpui::test]
fn a_focused_plugin_row_answers_its_keys_through_its_actions(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_broken);
    cx.run_until_parked();
    open_tool(cx, "dev.test.broken");
    wait_until(cx, |cx| {
        plugin_log(cx, "dev.test.broken").contains("boom in load")
    });
    open_settings(cx, window);
    click(cx, window, "settings-section-installed");
    focus_plugin_row(cx, window, "plugin-row-dev.test.broken");

    // Enter is TogglePluginDetails for the row; L is ShowPluginLogs.
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    assert!(
        present(cx, window, "plugin-logs-dev.test.broken"),
        "details opened"
    );
    cx.simulate_keystrokes(window, "l");
    cx.run_until_parked();
    wait_until(cx, |cx| {
        value_of(cx, window, "plugin-log-dev.test.broken")
            .is_some_and(|text| text.contains("boom in load"))
    });
}

fn set_preference(cx: &mut TestAppContext, key: &str, value: serde_json::Value) {
    let set = cx.update(|cx| {
        Workspace::dispatch(
            Op::Preference(kg_domain::PreferenceOp::Set {
                key: key.into(),
                value,
            }),
            cx,
        )
    });
    cx.foreground_executor().block_test(set).unwrap();
    cx.run_until_parked();
}

#[gpui::test]
fn a_panel_saved_as_collapsed_by_an_older_kagan_still_shows_its_body(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, |data| {
        let store = kg_store::Store::open(data.join("kagan.sqlite3")).unwrap();
        store
            .set_setting("panel.needs-you.collapsed", &json!(true))
            .unwrap();
    });
    let _asked =
        cx.update(|cx| Workspace::ask_for_person(None, None, "Waiting?".into(), vec![], cx));
    cx.run_until_parked();
    show_questions(cx, window);
    wait_until(cx, |cx| shows(cx, window, "needs-you-body"));
    assert!(!shows(cx, window, "panel-toggle-needs-you"));
}

const NAVIGATOR_PANEL: &str = "panel-dev.kagan.navigator-notes";
#[gpui::test]
fn a_panel_a_plugin_opens_stays_open_when_a_preference_changes(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_navigator);
    cx.run_until_parked();
    crate::tests::kagan::run_navigator(cx, "panel");
    wait_until(cx, |cx| shows(cx, window, "plugin-tool-body"));
    wait_until(cx, |cx| {
        web_panel_shown(cx, window, "dev.kagan.navigator", "notes")
    });
    set_preference(cx, "main.left-width", json!(300.));
    cx.run_until_parked();
    assert!(shows(cx, window, "plugin-tool-body"));
    assert!(web_panel_shown(cx, window, "dev.kagan.navigator", "notes"));
    assert!(!shows(cx, window, NAVIGATOR_PANEL));
}

fn plugin_enabled(cx: &mut TestAppContext, id: &str) -> bool {
    cx.update(|cx| {
        PluginHost::try_global(cx)
            .expect("plugin host")
            .read(cx)
            .status()
            .iter()
            .find(|status| status.id.0 == id)
            .expect("plugin listed")
            .enabled
    })
}

/// Opens the broken panel and moves focus from the card by `steps` Tabs: 0 is the card, 1 is
/// Reload, 2 is Logs, 3 is Disable, 4 is Details.
fn focus_past_the_card(cx: &mut TestAppContext, window: AnyWindowHandle, steps: usize) {
    let card = format!("{BROKEN}-failed");
    let mut focused = false;
    for _ in 0..40 {
        cx.simulate_keystrokes(window, "tab");
        cx.run_until_parked();
        if focused_of_name(cx, window, &card) {
            focused = true;
            break;
        }
    }
    assert!(focused, "the card takes focus");
    for _ in 0..steps {
        cx.simulate_keystrokes(window, "tab");
        cx.run_until_parked();
    }
    if steps > 0 {
        assert!(!focused_of_name(cx, window, &card), "a button has focus");
    }
}

#[gpui::test]
fn space_on_the_card_is_the_row_key_that_disables_the_plugin(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_broken);
    cx.run_until_parked();
    open_tool(cx, "dev.test.broken");
    wait_until(cx, |cx| shows(cx, window, &format!("{BROKEN}-failed")));

    focus_past_the_card(cx, window, 0);
    press_key(cx, window, "space");
    wait_until(cx, |cx| !plugin_enabled(cx, "dev.test.broken"));
}

#[gpui::test]
fn enter_and_space_on_a_tab_select_it(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = crate::tests::kagan::run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    let _asked =
        cx.update(|cx| Workspace::ask_for_person(None, None, "Waiting?".into(), vec![], cx));
    cx.run_until_parked();
    show_questions(cx, window);
    wait_until(cx, |cx| shows(cx, window, "needs-you-body"));
    assert!(shows(cx, window, "changes-header"));
    // The keyboard's own walk out of the terminal and into the drawer; a click stays where it is.
    cx.simulate_keystrokes(window, "f6");
    cx.simulate_keystrokes(window, "f6");
    cx.run_until_parked();
    assert!(
        focused_of_name(cx, window, "needs-you-header"),
        "the section key lands on the chosen tab"
    );

    for (header, key, body) in [
        ("changes-header", "enter", "changes-body"),
        ("needs-you-header", "space", "needs-you-body"),
    ] {
        let mut focused = false;
        for _ in 0..40 {
            if focused_of_name(cx, window, header) {
                focused = true;
                break;
            }
            cx.simulate_keystrokes(window, "tab");
            cx.run_until_parked();
        }
        assert!(focused, "{header} takes focus");
        press_key(cx, window, key);
        assert!(shows(cx, window, body), "{key} selects {header}");
    }
    assert!(!shows(cx, window, "changes-body"));
}
#[gpui::test]
fn kg_ui_reloads_a_plugin_that_asks_nothing(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_broken);
    cx.run_until_parked();
    open_tool(cx, "dev.test.broken");
    wait_until(cx, |cx| shows(cx, window, &format!("{BROKEN}-failed")));
    wait_until(cx, |cx| {
        plugin_log(cx, "dev.test.broken").contains("boom in load")
    });
    let clicked = run_op(
        cx,
        Op::Ui(UiOp::Click {
            element_id: format!("{BROKEN}-reload"),
            within: None,
            window: 0,
        }),
    );
    assert_eq!(clicked, OpResult::Done);
    wait_until(cx, |cx| {
        plugin_log(cx, "dev.test.broken").contains("reloaded")
    });
}

#[gpui::test]
fn kg_ui_reload_with_new_powers_still_asks_the_person(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open_with_plugins_then(cx, install_broken);
    cx.run_until_parked();
    open_tool(cx, "dev.test.broken");
    wait_until(cx, |cx| shows(cx, window, &format!("{BROKEN}-failed")));
    wait_until(cx, |cx| {
        plugin_log(cx, "dev.test.broken").contains("boom in load")
    });
    let manifest_path = data.path().join("broken/kagan.json");
    let mut manifest: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&manifest_path).unwrap()).unwrap();
    manifest["powers"] = json!({"clipboard": {"write": true}});
    std::fs::write(&manifest_path, manifest.to_string()).unwrap();

    let clicked = run_op(
        cx,
        Op::Ui(UiOp::Click {
            element_id: format!("{BROKEN}-reload"),
            within: None,
            window: 0,
        }),
    );
    assert_eq!(clicked, OpResult::Done);
    wait_until(cx, |cx| approvals_waiting(cx) == 1);
    cx.run_until_parked();
    assert!(!plugin_log(cx, "dev.test.broken").contains("reloaded"));
    let id = cx.update(|cx| {
        Workspace::global(cx)
            .read(cx)
            .approvals()
            .next()
            .expect("the reload asks the person")
            .id
            .clone()
    });
    let approve = format!("answer-{}-approve", id.0);
    wait_until(cx, |cx| shows(cx, window, &approve));
    let refused = ui(
        cx,
        UiOp::Click {
            element_id: approve.clone(),
            within: None,
            window: 0,
        },
    );
    assert!(
        matches!(refused, Err(OpError::Invalid(ref message)) if message == UI_PERSON_ONLY),
        "{refused:?}"
    );
    assert_eq!(approvals_waiting(cx), 1);
    click(cx, window, &approve);
    wait_until(cx, |cx| {
        plugin_log(cx, "dev.test.broken").contains("reloaded")
    });
}

#[gpui::test]
fn enter_on_reload_reloads_the_plugin(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_broken);
    cx.run_until_parked();
    open_tool(cx, "dev.test.broken");
    wait_until(cx, |cx| shows(cx, window, &format!("{BROKEN}-failed")));
    wait_until(cx, |cx| {
        plugin_log(cx, "dev.test.broken").contains("boom in load")
    });

    focus_past_the_card(cx, window, 1);
    press_key(cx, window, "enter");
    wait_until(cx, |cx| {
        plugin_log(cx, "dev.test.broken").contains("reloaded")
    });
    assert!(plugin_enabled(cx, "dev.test.broken"));
}

#[gpui::test]
fn enter_on_logs_shows_the_plugins_log(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_broken);
    cx.run_until_parked();
    open_tool(cx, "dev.test.broken");
    wait_until(cx, |cx| shows(cx, window, &format!("{BROKEN}-failed")));
    wait_until(cx, |cx| {
        plugin_log(cx, "dev.test.broken").contains("boom in load")
    });

    focus_past_the_card(cx, window, 2);
    press_key(cx, window, "enter");
    assert!(
        shows(cx, window, "settings-group-installed"),
        "Enter did not open the installed page"
    );
    wait_until(cx, |cx| {
        value_of(cx, window, "plugin-log-dev.test.broken")
            .is_some_and(|text| text.contains("boom in load"))
    });
    assert!(plugin_enabled(cx, "dev.test.broken"));
}

#[gpui::test]
fn enter_and_space_on_details_show_and_hide_the_error(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_broken);
    cx.run_until_parked();
    open_tool(cx, "dev.test.broken");
    wait_until(cx, |cx| shows(cx, window, &format!("{BROKEN}-failed")));

    let error = format!("{BROKEN}-error");
    focus_past_the_card(cx, window, 4);
    assert!(!shows(cx, window, &error));
    press_key(cx, window, "enter");
    wait_until(cx, |cx| {
        value_of(cx, window, &error).is_some_and(|text| text.contains("boom in load"))
    });
    press_key(cx, window, "space");
    assert!(!shows(cx, window, &error), "Space did not hide the error");
    assert!(plugin_enabled(cx, "dev.test.broken"));
}

#[gpui::test]
fn enter_on_disable_turns_the_plugin_off(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_broken);
    cx.run_until_parked();
    open_tool(cx, "dev.test.broken");
    wait_until(cx, |cx| shows(cx, window, &format!("{BROKEN}-failed")));

    focus_past_the_card(cx, window, 3);
    press_key(cx, window, "enter");
    wait_until(cx, |cx| !plugin_enabled(cx, "dev.test.broken"));
}

#[gpui::test]
fn x_on_a_plugin_row_asks_before_removing_it(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_broken);
    cx.run_until_parked();
    open_tool(cx, "dev.test.broken");
    open_settings(cx, window);
    click(cx, window, "settings-section-installed");
    focus_plugin_row(cx, window, "plugin-row-dev.test.broken");
    assert_eq!(approvals_waiting(cx), 0);

    cx.simulate_keystrokes(window, "x");
    wait_until(cx, |cx| approvals_waiting(cx) == 1);
    assert!(plugin_enabled(cx, "dev.test.broken"));
}

// The host's log is one JSON object per line. A person reads a time, a level and the message.
#[gpui::test]
fn the_plugin_log_reads_as_time_level_and_message(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_broken);
    cx.run_until_parked();
    open_tool(cx, "dev.test.broken");
    wait_until(cx, |cx| {
        plugin_log(cx, "dev.test.broken").contains("boom in load")
    });
    click(cx, window, &format!("{BROKEN}-logs"));
    cx.run_until_parked();
    wait_until(cx, |cx| {
        value_of(cx, window, "plugin-log-dev.test.broken")
            .is_some_and(|text| text.contains("boom in load"))
    });
    let shown = value_of(cx, window, "plugin-log-dev.test.broken").expect("the log");
    let raw = plugin_log(cx, "dev.test.broken");
    let line = raw
        .lines()
        .find(|line| line.contains("boom in load"))
        .expect("the failure's line");
    let record: serde_json::Value = serde_json::from_str(line).expect("a log record");
    let at = record["at"].as_i64().expect("milliseconds");
    let level = record["level"].as_str().expect("a level");
    let clock = jiff::Timestamp::from_millisecond(at)
        .expect("a time")
        .to_zoned_datetime(jiff::tz::TimeZone::system())
        .strftime("%H:%M:%S")
        .to_string();
    let entry = shown
        .lines()
        .find(|line| line.contains("boom in load"))
        .expect("the failure's line, formatted");
    assert!(
        entry.starts_with(&format!("{clock} {level} ")),
        "time, then level: {entry} (raw {line})"
    );
    assert!(
        !shown.starts_with('{'),
        "the log is not JSON to read: {shown}"
    );
}
