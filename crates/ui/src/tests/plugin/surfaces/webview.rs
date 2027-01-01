use crate::kagan::web_panel::frame;
use std::path::Path;

use gpui::{AnyWindowHandle, AppContext as _, TestAppContext};
use kg_core::Workspace;
#[cfg(target_os = "macos")]
use kg_domain::PluginOp;
use kg_domain::{KeymapOp, Op, OpError, OpResult, PluginId, SurfaceOp, UI_PERSON_ONLY, UiOp};
use serde_json::json;

use super::{close_surface, manifest, open_surface, run, tab_to, wide, write_plugin};
use crate::tests::kagan::{
    add_project, approval_answer, approvals_waiting, ask_delete_plugin, bounds_of, chord, click,
    draw_frame as draw_page, focused_of, label, open_with_plugins_then, plugin_log, press_key,
    pressed, shows, ui, wait_until,
};

pub(in crate::tests) const WEB_PANEL: &str = "dev.test.web-panel";

pub(in crate::tests) const WEB_PANEL_SOURCE: &str = r"// @ts-check
";

pub(in crate::tests) fn install_web_panel(data: &Path) {
    let ui = data.join("web-panel").join("ui");
    std::fs::create_dir_all(&ui).unwrap();
    std::fs::write(ui.join("index.html"), "<p>page</p>").unwrap();
    write_plugin(
        data,
        "web-panel",
        &manifest(
            WEB_PANEL,
            "Web panel",
            json!([
                {"id": "board", "title": "Board", "web": "ui/index.html", "placement": "right"},
                {"id": "stage", "title": "Stage", "web": "ui/index.html", "placement": "center"}
            ]),
            false,
        ),
        WEB_PANEL_SOURCE,
    );
}

pub(in crate::tests) fn web_panel_id(plugin: &str, id: &str) -> String {
    format!("web-panel-panel-{plugin}-{id}")
}

#[gpui::test]
fn a_web_panel_is_labeled_for_kg_ui(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_web_panel);
    wide(cx, window);
    open_surface(cx, WEB_PANEL, "board").unwrap();
    let right = web_panel_id(WEB_PANEL, "board");
    wait_until(cx, |cx| shows(cx, window, &right));
    assert_eq!(label(cx, window, &right), "Board");

    open_surface(cx, WEB_PANEL, "stage").unwrap();
    let center = web_panel_id(WEB_PANEL, "stage");
    wait_until(cx, |cx| shows(cx, window, &center));
    assert_eq!(label(cx, window, &center), "Stage");
}

#[gpui::test]
fn a_center_web_panel_keeps_its_page_in_the_opening_frame(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open_with_plugins_then(cx, install_web_panel);
    wide(cx, window);
    let plugin = PluginId(WEB_PANEL.into());
    let load = cx.update(|cx| {
        kg_plugins::PluginHost::global(cx).update(cx, |host, cx| host.load_plugin(&plugin, cx))
    });
    cx.foreground_executor().block_test(load).unwrap();
    let slot = format!("panel-{WEB_PANEL}-stage");
    cx.update(|cx| {
        crate::kagan::testing_page(&plugin, "stage", "ui/index.html", &slot, true, cx);
    });
    cx.update_window(window, |_, window, cx| {
        kagan
            .update(cx, |kagan, cx| {
                kagan.commit(
                    kg_domain::SurfaceOp::Open {
                        plugin: plugin.clone(),
                        id: "stage".into(),
                    },
                    None,
                    window,
                    cx,
                    None,
                )
            })
            .unwrap();
        crate::ui_dispatch::render_frame(window, cx);
    })
    .unwrap();
    assert!(
        cx.update(|cx| crate::kagan::page_held(&slot, cx)),
        "the opening frame evicted the center page it had open"
    );
}

// The page is native, so it starts 8 points inside the drawer and its seam never sits under it.
#[gpui::test]
fn a_web_panel_in_the_drawer_starts_clear_of_its_seam(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_web_panel);
    wide(cx, window);
    open_surface(cx, WEB_PANEL, "board").unwrap();
    let page = web_panel_id(WEB_PANEL, "board");
    wait_until(cx, |cx| shows(cx, window, &page));
    let edge = f32::from(bounds_of(cx, window, "right-sidebar").origin.x);
    let inset = f32::from(bounds_of(cx, window, &page).origin.x) - edge;
    assert!(
        inset >= 8. - 0.5,
        "the page starts {inset} inside the drawer"
    );
}

fn open_stage_page(
    cx: &mut TestAppContext,
) -> (
    crate::kagan::web_panel::FakePage,
    gpui::Entity<crate::kagan::Kagan>,
    AnyWindowHandle,
    tempfile::TempDir,
) {
    let (kagan, window, data) = open_with_plugins_then(cx, install_web_panel);
    wide(cx, window);
    open_surface(cx, WEB_PANEL, "stage").unwrap();
    let center = web_panel_id(WEB_PANEL, "stage");
    wait_until(cx, |cx| shows(cx, window, &center));
    let page = crate::kagan::web_panel::fake_page(WEB_PANEL, "stage");
    let plugin = PluginId(WEB_PANEL.into());
    let slot = format!("panel-{WEB_PANEL}-stage");
    cx.update(|cx| {
        crate::kagan::testing_page(&plugin, "stage", "ui/index.html", &slot, true, cx);
    });
    draw_page(cx, window);
    (page, kagan, window, data)
}

#[gpui::test]
fn keyboard_reaches_a_plugin_page_and_focuses_it(cx: &mut TestAppContext) {
    let (page, _kagan, window, _data) = open_stage_page(cx);
    let body_id = format!("panel-{WEB_PANEL}-stage-body");
    assert_eq!(focused_of(cx, window, "surface-close"), Some(true));
    tab_to(cx, window, &body_id);
    assert_eq!(focused_of(cx, window, &body_id), Some(true));
    assert!(page.focused(), "focusing the slot did not focus the page");
    cx.update_window(window, |_, window, cx| window.focus_next(cx))
        .unwrap();
    draw_page(cx, window);
    assert_ne!(focused_of(cx, window, &body_id), Some(true));
    assert!(
        !page.focused(),
        "focus leaving the slot did not take the keyboard back from the page"
    );
}

#[gpui::test]
fn enter_and_space_close_a_web_page_only_from_its_close_button(cx: &mut TestAppContext) {
    let (page, _kagan, window, _data) = open_stage_page(cx);
    let center = web_panel_id(WEB_PANEL, "stage");
    let body_id = format!("panel-{WEB_PANEL}-stage-body");
    for key in ["enter", "space"] {
        open_surface(cx, WEB_PANEL, "stage").unwrap();
        wait_until(cx, |cx| shows(cx, window, &center));
        tab_to(cx, window, &body_id);
        assert_eq!(focused_of(cx, window, &body_id), Some(true));
        assert!(page.focused(), "the page takes the keyboard");
        press_key(cx, window, key);
        assert!(
            shows(cx, window, &center),
            "{key} inside the page closed it"
        );
        assert!(shows(cx, window, "surface-page"));

        close_surface(cx, WEB_PANEL, "stage").unwrap();
        cx.run_until_parked();
        open_surface(cx, WEB_PANEL, "stage").unwrap();
        wait_until(cx, |cx| shows(cx, window, &center));
        assert_eq!(focused_of(cx, window, "surface-close"), Some(true));
        press_key(cx, window, key);
        wait_until(cx, |cx| !shows(cx, window, &center));
        assert!(!shows(cx, window, "surface-page"));
    }
}

#[gpui::test]
fn tab_at_the_page_edge_leaves_the_page(cx: &mut TestAppContext) {
    let (page, _kagan, window, _data) = open_stage_page(cx);
    let body_id = format!("panel-{WEB_PANEL}-stage-body");
    tab_to(cx, window, &body_id);
    assert!(cx.update(|cx| page.tab(false, cx)));
    draw_page(cx, window);
    assert_ne!(
        focused_of(cx, window, &body_id),
        Some(true),
        "Shift+Tab at the page edge did not leave the page"
    );
    assert!(!page.focused(), "the page kept the keyboard after leaving");
    tab_to(cx, window, &body_id);
    assert!(cx.update(|cx| page.tab(true, cx)));
    draw_page(cx, window);
    assert_ne!(
        focused_of(cx, window, &body_id),
        Some(true),
        "Tab at the page edge did not leave the page"
    );
    assert!(!page.focused(), "the page kept the keyboard after leaving");
}

#[gpui::test]
fn tab_from_an_unfocused_page_leaves_host_focus_alone(cx: &mut TestAppContext) {
    let (page, _kagan, window, _data) = open_stage_page(cx);
    assert_eq!(focused_of(cx, window, "surface-close"), Some(true));
    for forward in [true, false] {
        assert!(cx.update(|cx| page.tab(forward, cx)));
        draw_page(cx, window);
        assert_eq!(
            focused_of(cx, window, "surface-close"),
            Some(true),
            "a background page moved host focus"
        );
        assert!(!page.focused(), "a background page took the keyboard");
    }
}

#[gpui::test]
fn a_busy_reply_reaches_a_page_after_a_full_queue(cx: &mut TestAppContext) {
    let (page, _kagan, window, _data) = open_stage_page(cx);
    let expected = crate::web::page_reply("7", &Err("busy".into())).unwrap();
    let accepted = cx.update(|cx| {
        for _ in 0..crate::web::PAGE_IPC_QUEUE {
            assert!(page.accept(r#"["unknown"]"#, cx));
        }
        page.accept(r#"["request","7",{"ask":true}]"#, cx)
    });
    assert!(accepted);
    assert!(
        page.scripts().is_empty(),
        "the busy reply was delivered before the page could run"
    );
    draw_page(cx, window);
    assert!(
        page.scripts().iter().any(|script| script == &expected),
        "the busy reply was lost: {:?}",
        page.scripts()
    );
}

#[gpui::test]
fn busy_replies_beyond_the_cap_are_dropped(cx: &mut TestAppContext) {
    let (page, _kagan, window, _data) = open_stage_page(cx);
    let flood = crate::web::MAX_PAGE_REQUESTS * 3;
    let accepted = cx.update(|cx| {
        for _ in 0..crate::web::PAGE_IPC_QUEUE {
            assert!(page.accept(r#"["unknown"]"#, cx));
        }
        (0..flood).all(|id| page.accept(&format!(r#"["request","{id}",{{"ask":true}}]"#), cx))
    });
    assert!(accepted);
    draw_page(cx, window);
    assert_eq!(
        page.scripts().len(),
        crate::web::MAX_PAGE_REQUESTS,
        "deferred busy replies were not capped and drained"
    );
}

#[gpui::test]
fn a_stopped_page_logs_once_and_ignores_queued_messages(cx: &mut TestAppContext) {
    let (page, _kagan, window, _data) = open_stage_page(cx);
    let plugin = PluginId(WEB_PANEL.into());
    let slot = format!("panel-{WEB_PANEL}-stage");
    let sent = cx.update(|cx| {
        let stop = crate::kagan::page_failed(&plugin, "stage", cx);
        let again = crate::kagan::page_failed(&plugin, "stage", cx);
        let escape = page.escape(false, cx);
        (stop, again, escape)
    });
    assert_eq!(sent, (true, true, true));
    draw_page(cx, window);
    let log = plugin_log(cx, WEB_PANEL);
    assert_eq!(
        log.matches("the page stopped").count(),
        1,
        "a stopped page was reported twice: {log}"
    );
    assert!(
        cx.update(|cx| crate::kagan::page_held(&slot, cx)),
        "a message queued behind Stop was delivered"
    );
}

#[gpui::test]
fn a_load_failure_shows_the_plain_page_note_and_logs_it(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_web_panel);
    wide(cx, window);
    open_surface(cx, WEB_PANEL, "stage").unwrap();
    let center = web_panel_id(WEB_PANEL, "stage");
    wait_until(cx, |cx| shows(cx, window, &center));
    let plugin = PluginId(WEB_PANEL.into());
    let slot = format!("panel-{WEB_PANEL}-stage");
    cx.update(|cx| {
        crate::kagan::testing_page(&plugin, "stage", "ui/index.html", &slot, true, cx);
        assert!(crate::kagan::page_load_failed(&plugin, "stage", cx));
    });
    draw_page(cx, window);
    let note = cx
        .update(|cx| crate::kagan::web_panel::failed(&slot, cx))
        .expect("the failed load was noted");
    assert!(note.contains("could not load"), "{note}");
    assert!(note.contains("reload the plugin"), "{note}");
    let log = plugin_log(cx, WEB_PANEL);
    assert!(log.contains("the page could not load"), "{log}");
    assert!(cx.update(|cx| crate::kagan::page_held(&slot, cx)));
}

#[gpui::test]
fn a_host_chord_reaches_its_action_while_a_page_is_focused(cx: &mut TestAppContext) {
    let (page, kagan, window, _data) = open_stage_page(cx);
    let before = kagan.read_with(cx, |kagan, _| kagan.left_open());
    let shortcut = chord("ToggleSidebar");
    let handled = cx
        .update_window(window, |_, window, cx| page.press(&shortcut, window, cx))
        .unwrap();
    cx.run_until_parked();
    assert!(handled, "{shortcut} was left to the page");
    assert_ne!(
        kagan.read_with(cx, |kagan, _| kagan.left_open()),
        before,
        "the host chord did not run its action"
    );
    for key in ["n".to_owned(), pressed("primary-g"), pressed("secondary-x")] {
        let ignored = cx
            .update_window(window, |_, window, cx| page.press(&key, window, cx))
            .unwrap();
        assert!(!ignored, "{key} was taken from the page");
    }
}

#[gpui::test]
fn a_saved_multi_key_host_chord_does_not_start_from_a_page(cx: &mut TestAppContext) {
    let (page, kagan, window, _data) = open_stage_page(cx);
    let set = cx.update(|cx| {
        Workspace::dispatch(
            Op::Keymap(KeymapOp::Set {
                action: "ToggleSidebar".into(),
                key: "secondary-alt-x z".into(),
                reset: false,
                replace: false,
            }),
            cx,
        )
    });
    cx.foreground_executor().block_test(set).unwrap();
    cx.run_until_parked();
    let before = kagan.read_with(cx, |kagan, _| kagan.left_open());
    let keys: Vec<_> = pressed("secondary-alt-x z")
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    for key in &keys {
        let handled = cx
            .update_window(window, |_, window, cx| page.press(key, window, cx))
            .unwrap();
        assert!(!handled, "{key} was taken from the page");
        cx.run_until_parked();
    }
    let lingering = cx
        .update_window(window, |_, window, _| {
            window.pending_input_keystrokes().is_some()
        })
        .unwrap();
    assert!(
        !lingering,
        "a multi-key page key stayed pending in the window"
    );
    assert_eq!(
        kagan.read_with(cx, |kagan, _| kagan.left_open()),
        before,
        "the multi-key chord ran from the page"
    );
}

#[gpui::test]
fn escape_closes_a_center_page_only_when_the_page_did_not_prevent_it(cx: &mut TestAppContext) {
    let (page, _kagan, window, _data) = open_stage_page(cx);
    let center = web_panel_id(WEB_PANEL, "stage");
    assert!(
        !cx.update(|cx| page.escape(true, cx)),
        "a page that prevented Escape posted the escape message"
    );
    draw_page(cx, window);
    assert!(shows(cx, window, &center));

    assert!(
        cx.update(|cx| page.escape(false, cx)),
        "the bridge's escape message did not reach the host"
    );
    wait_until(cx, |cx| {
        draw_page(cx, window);
        !shows(cx, window, &center)
    });
}

#[gpui::test]
fn escape_from_another_panel_does_not_close_the_center_page(cx: &mut TestAppContext) {
    let (_page, _kagan, window, _data) = open_stage_page(cx);
    let center = web_panel_id(WEB_PANEL, "stage");
    let plugin = PluginId(WEB_PANEL.into());
    let slot = format!("panel-{WEB_PANEL}-board");
    cx.update(|cx| {
        crate::kagan::testing_page(&plugin, "board", "ui/index.html", &slot, true, cx);
    });
    let other = crate::kagan::web_panel::fake_page(WEB_PANEL, "board");
    assert!(
        cx.update(|cx| other.escape(false, cx)),
        "the other panel's escape did not reach the host"
    );
    draw_page(cx, window);
    cx.run_until_parked();
    assert!(
        shows(cx, window, &center),
        "another panel's escape closed the center page"
    );
}

fn open_board_and_stage(
    cx: &mut TestAppContext,
) -> (
    crate::kagan::web_panel::FakePage,
    crate::kagan::web_panel::FakePage,
    AnyWindowHandle,
    tempfile::TempDir,
) {
    let (_kagan, window, data) = open_with_plugins_then(cx, install_web_panel);
    wide(cx, window);
    open_surface(cx, WEB_PANEL, "board").unwrap();
    wait_until(cx, |cx| {
        shows(cx, window, &web_panel_id(WEB_PANEL, "board"))
    });
    open_surface(cx, WEB_PANEL, "stage").unwrap();
    wait_until(cx, |cx| {
        shows(cx, window, &web_panel_id(WEB_PANEL, "stage"))
    });
    let board = crate::kagan::web_panel::fake_page(WEB_PANEL, "board");
    let stage = crate::kagan::web_panel::fake_page(WEB_PANEL, "stage");
    (board, stage, window, data)
}

fn publish_board_and_stage(cx: &mut TestAppContext, window: AnyWindowHandle) {
    let plugin = PluginId(WEB_PANEL.into());
    cx.update(|cx| {
        crate::kagan::testing_page(
            &plugin,
            "board",
            "ui/index.html",
            &format!("panel-{WEB_PANEL}-board"),
            true,
            cx,
        );
        crate::kagan::testing_page(
            &plugin,
            "stage",
            "ui/index.html",
            &format!("panel-{WEB_PANEL}-stage"),
            true,
            cx,
        );
    });
    draw_page(cx, window);
}

fn panel_node_id(plugin: &str, panel: &str) -> String {
    frame::node_id(&format!("panel-{plugin}-{panel}"))
}

fn open_board(
    cx: &mut TestAppContext,
    controls: Vec<crate::kagan::web_panel::FakeControl>,
) -> (
    crate::kagan::web_panel::FakePage,
    AnyWindowHandle,
    tempfile::TempDir,
) {
    let (kagan, window, data) = open_with_plugins_then(cx, install_web_panel);
    let _ = kagan;
    wide(cx, window);
    open_surface(cx, WEB_PANEL, "board").unwrap();
    let right = web_panel_id(WEB_PANEL, "board");
    wait_until(cx, |cx| shows(cx, window, &right));
    let page = crate::kagan::web_panel::fake_page(WEB_PANEL, "board");
    page.controls(controls);
    let plugin = PluginId(WEB_PANEL.into());
    let slot = format!("panel-{WEB_PANEL}-board");
    cx.update(|cx| {
        crate::kagan::testing_page(&plugin, "board", "ui/index.html", &slot, true, cx);
    });
    cx.update_window(window, |_, window, cx| {
        crate::ui_dispatch::render_frame(window, cx);
    })
    .unwrap();
    (page, window, data)
}

#[gpui::test]
fn a_kg_ui_snapshot_lists_a_web_panels_controls_with_refs(cx: &mut TestAppContext) {
    use crate::kagan::web_panel::FakeControl;

    let (_page, _window, _data) = open_board(
        cx,
        vec![
            FakeControl::new("textbox", "Name").value("Ada"),
            FakeControl::new("button", "Send").focused(),
            FakeControl::new("checkbox", "Mute")
                .checked(true)
                .disabled(),
        ],
    );
    let node_id = panel_node_id(WEB_PANEL, "board");
    let Ok(OpResult::Ui(snapshot)) = ui(cx, UiOp::Snapshot { window: 0 }) else {
        panic!("a snapshot");
    };
    let node = snapshot
        .elements
        .iter()
        .find(|element| element.role.as_deref() == Some("Document"))
        .expect("the web panel node");
    assert_eq!(node.id, node_id);
    assert_eq!(node.label.as_deref(), Some("Board"));
    assert_eq!(node.value, None);
    assert_eq!(node.hint, None);
    let controls: Vec<_> = snapshot
        .elements
        .iter()
        .filter(|element| element.id.starts_with(&format!("{node_id}/")))
        .collect();
    assert_eq!(controls.len(), 3, "{controls:?}");
    assert_eq!(controls[0].id, format!("{node_id}/1"));
    assert_eq!(controls[0].role.as_deref(), Some("textbox"));
    assert_eq!(controls[0].label.as_deref(), Some("Name"));
    assert_eq!(controls[0].value.as_deref(), Some("Ada"));
    assert_eq!(controls[0].focused, Some(false));
    assert_eq!(controls[0].disabled, Some(false));
    assert_eq!(controls[1].id, format!("{node_id}/2"));
    assert_eq!(controls[1].role.as_deref(), Some("button"));
    assert_eq!(controls[1].label.as_deref(), Some("Send"));
    assert_eq!(controls[1].focused, Some(true));
    assert_eq!(controls[2].id, format!("{node_id}/3"));
    assert_eq!(controls[2].selected, Some(true));
    assert_eq!(controls[2].disabled, Some(true));
    assert!(
        !snapshot
            .elements
            .iter()
            .any(|element| element.hint.as_deref() == Some("kg ui cannot drive this page"))
    );
    let OpResult::SurfaceSnapshot(surface) = run(
        cx,
        Op::Surface(SurfaceOp::Snapshot {
            plugin: PluginId(WEB_PANEL.into()),
            id: "board".into(),
            diff: false,
        }),
    )
    .unwrap() else {
        panic!("a surface snapshot");
    };
    assert_eq!(surface.controls.len(), 3);
    assert_eq!(surface.controls[1].name, "Send");
}

#[gpui::test]
fn a_kg_ui_drag_across_two_panels_is_refused(cx: &mut TestAppContext) {
    use crate::kagan::web_panel::FakeControl;

    let (board, stage, window, _data) = open_board_and_stage(cx);
    board.controls(vec![
        FakeControl::new("button", "Card"),
        FakeControl::new("region", "In progress"),
    ]);
    stage.controls(vec![
        FakeControl::new("button", "Card"),
        FakeControl::new("region", "In progress"),
    ]);
    publish_board_and_stage(cx, window);
    let board_node = panel_node_id(WEB_PANEL, "board");
    let stage_node = panel_node_id(WEB_PANEL, "stage");
    let crossed = ui(
        cx,
        UiOp::Drag {
            from: format!("{board_node}/1"),
            to: format!("{stage_node}/2"),
            at: kg_domain::DropSide::Bottom,
            within: None,
            hold: false,
            window: 0,
        },
    );
    assert!(
        matches!(crossed, Err(OpError::Invalid(ref message)) if message.contains("same panel")),
        "{crossed:?}"
    );
    assert!(board.scripts().is_empty() && stage.scripts().is_empty());
}

#[gpui::test]
fn a_kg_ui_page_drag_is_refused_while_a_native_drag_is_held(cx: &mut TestAppContext) {
    use crate::kagan::web_panel::FakeControl;

    let (page, _window, data) = open_board(
        cx,
        vec![
            FakeControl::new("button", "Card"),
            FakeControl::new("region", "In progress"),
        ],
    );
    let first_dir = data.path().join("first");
    let second_dir = data.path().join("second");
    std::fs::create_dir_all(&first_dir).unwrap();
    std::fs::create_dir_all(&second_dir).unwrap();
    let first = add_project(cx, &first_dir);
    let second = add_project(cx, &second_dir);
    assert_eq!(
        ui(
            cx,
            UiOp::Drag {
                from: format!("project-{}", second.id.0),
                to: format!("project-{}", first.id.0),
                at: kg_domain::DropSide::Top,
                within: None,
                hold: true,
                window: 0,
            },
        ),
        Ok(OpResult::Done)
    );
    let node_id = panel_node_id(WEB_PANEL, "board");
    let drag = ui(
        cx,
        UiOp::Drag {
            from: format!("{node_id}/1"),
            to: format!("{node_id}/2"),
            at: kg_domain::DropSide::Bottom,
            within: None,
            hold: false,
            window: 0,
        },
    );
    assert_eq!(
        drag,
        Err(OpError::Invalid(
            "a drag is held; finish it with kg ui drop or cancel it with kg ui key escape".into()
        ))
    );
    assert!(
        page.scripts().is_empty(),
        "the page script ran while a native drag was held"
    );
}

#[gpui::test]
fn a_surface_snapshot_diff_uses_the_previous_panel_snapshot(cx: &mut TestAppContext) {
    use crate::kagan::web_panel::FakeControl;

    let controls: Vec<FakeControl> = (1..=12)
        .map(|index| FakeControl::new("button", &format!("Item {index} padding padding")))
        .collect();
    let (page, _window, _data) = open_board(cx, controls);
    let plugin = PluginId(WEB_PANEL.into());
    let mut snapshot = |diff| {
        let plugin = plugin.clone();
        run(
            cx,
            Op::Surface(SurfaceOp::Snapshot {
                plugin,
                id: "board".into(),
                diff,
            }),
        )
    };
    let Ok(OpResult::SurfaceSnapshot(full)) = snapshot(false) else {
        panic!("a full snapshot");
    };
    assert_eq!(full.controls.len(), 12);
    let mut changed: Vec<FakeControl> = (1..=12)
        .map(|index| FakeControl::new("button", &format!("Item {index} padding padding")))
        .collect();
    changed[1] = FakeControl::new("button", "Item 2 padding padding").value("changed");
    page.controls(changed);
    let Ok(OpResult::SurfaceSnapshot(diff)) = snapshot(true) else {
        panic!("a diff snapshot");
    };
    let only = diff.controls.as_slice();
    assert_eq!(only.len(), 1);
    assert_eq!(
        (only[0].ref_id, only[0].value.as_deref()),
        (2, Some("changed"))
    );
    assert!(
        diff.text.starts_with("... 11 unchanged controls"),
        "{}",
        diff.text
    );
}

#[gpui::test]
fn closing_reloading_or_unloading_a_web_panel_resets_its_snapshot_baseline(
    cx: &mut TestAppContext,
) {
    use crate::kagan::web_panel::FakeControl;

    let controls: Vec<FakeControl> = (1..=12)
        .map(|index| FakeControl::new("button", &format!("Item {index} padding padding")))
        .collect();
    let (_page, window, _data) = open_board(cx, controls);
    let plugin = PluginId(WEB_PANEL.into());
    let snapshot = |cx: &mut TestAppContext, diff| {
        run(
            cx,
            Op::Surface(SurfaceOp::Snapshot {
                plugin: plugin.clone(),
                id: "board".into(),
                diff,
            }),
        )
    };
    let Ok(OpResult::SurfaceSnapshot(full)) = snapshot(cx, false) else {
        panic!("a full snapshot");
    };
    assert_eq!(full.controls.len(), 12);

    let kagan = cx.update(|cx| crate::kagan::front(cx).expect("a window").1);
    cx.update(|cx| {
        kagan.update(cx, |kagan, cx| {
            let result = crate::kagan::web_panel::load(&plugin, "board", None, kagan, cx);
            assert!(result.is_err(), "the simulated page has no native view");
        });
    });
    let Ok(OpResult::SurfaceSnapshot(after_reload)) = snapshot(cx, true) else {
        panic!("a snapshot after reload");
    };
    assert_eq!(after_reload, full);

    close_surface(cx, WEB_PANEL, "board").unwrap();
    open_surface(cx, WEB_PANEL, "board").unwrap();
    let right = web_panel_id(WEB_PANEL, "board");
    wait_until(cx, |cx| shows(cx, window, &right));
    let slot = format!("panel-{WEB_PANEL}-board");
    cx.update(|cx| {
        crate::kagan::testing_page(&plugin, "board", "ui/index.html", &slot, true, cx);
    });
    cx.update_window(window, |_, window, cx| {
        crate::ui_dispatch::render_frame(window, cx);
    })
    .unwrap();
    let Ok(OpResult::SurfaceSnapshot(after_close)) = snapshot(cx, true) else {
        panic!("a snapshot after close");
    };
    assert_eq!(after_close, full);

    cx.update(|cx| crate::kagan::drop_web_panel(&plugin, cx));
    cx.update(|cx| {
        crate::kagan::testing_page(&plugin, "board", "ui/index.html", &slot, true, cx);
    });
    let Ok(OpResult::SurfaceSnapshot(after_unload)) = snapshot(cx, true) else {
        panic!("a snapshot after unload");
    };
    assert_eq!(after_unload, full);
}

#[gpui::test]
fn a_normal_window_refuses_page_actions_but_reads_the_snapshot(cx: &mut TestAppContext) {
    use crate::kagan::web_panel::FakeControl;

    let (_kagan, window, _data) = open_with_plugins_then(cx, install_web_panel);
    wide(cx, window);
    open_surface(cx, WEB_PANEL, "board").unwrap();
    let right = web_panel_id(WEB_PANEL, "board");
    wait_until(cx, |cx| shows(cx, window, &right));
    let page = crate::kagan::web_panel::fake_page(WEB_PANEL, "board");
    page.controls(vec![FakeControl::new("button", "Send")]);
    let plugin = PluginId(WEB_PANEL.into());
    let slot = format!("panel-{WEB_PANEL}-board");
    cx.update(|cx| {
        crate::kagan::testing_page(&plugin, "board", "ui/index.html", &slot, true, cx);
    });
    cx.update_window(window, |_, window, cx| {
        crate::ui_dispatch::render_frame(window, cx);
    })
    .unwrap();
    let snapshot = run(
        cx,
        Op::Surface(SurfaceOp::Snapshot {
            plugin: plugin.clone(),
            id: "board".into(),
            diff: false,
        }),
    );
    assert!(
        matches!(snapshot, Ok(OpResult::SurfaceSnapshot(ref page)) if page.controls.len() == 1),
        "{snapshot:?}"
    );
    let refused = run(
        cx,
        Op::Surface(SurfaceOp::Click {
            plugin,
            id: "board".into(),
            ref_id: 1,
        }),
    );
    assert!(
        matches!(refused, Err(OpError::Invalid(ref message)) if message.contains("plugin preview window")),
        "{refused:?}"
    );
    let node_id = panel_node_id(WEB_PANEL, "board");
    let ui_refused = ui(
        cx,
        UiOp::Click {
            element_id: format!("{node_id}/1"),
            within: None,
            window: 0,
        },
    );
    assert!(
        matches!(ui_refused, Err(OpError::Invalid(ref message)) if message.contains("plugin preview window")),
        "{ui_refused:?}"
    );
    let drag_refused = ui(
        cx,
        UiOp::Drag {
            from: format!("{node_id}/1"),
            to: format!("{node_id}/1"),
            at: kg_domain::DropSide::Bottom,
            within: None,
            hold: false,
            window: 0,
        },
    );
    assert!(
        matches!(drag_refused, Err(OpError::Invalid(ref message)) if message.contains("plugin preview window")),
        "{drag_refused:?}"
    );
    assert!(page.clicked().is_empty());
}

fn assert_page_click_refused(cx: &mut TestAppContext, node_id: &str, reason: &str) {
    let clicked = ui(
        cx,
        UiOp::Click {
            element_id: format!("{node_id}/1"),
            within: None,
            window: 0,
        },
    );
    assert!(
        matches!(clicked, Err(OpError::Invalid(ref message)) if message.contains(reason)),
        "{clicked:?}"
    );
    let surface = run(
        cx,
        Op::Surface(SurfaceOp::Click {
            plugin: PluginId(WEB_PANEL.into()),
            id: "board".into(),
            ref_id: 1,
        }),
    );
    assert!(
        matches!(surface, Err(OpError::Invalid(ref message)) if message.contains(reason)),
        "{surface:?}"
    );
}

#[gpui::test]
fn a_page_loaded_from_a_web_address_is_snapshot_only(cx: &mut TestAppContext) {
    use crate::kagan::web_panel::FakeControl;

    let (page, _window, _data) = open_board(cx, vec![FakeControl::new("button", "Send")]);
    page.set_url("http://127.0.0.1:9/");
    let node_id = panel_node_id(WEB_PANEL, "board");
    let Ok(OpResult::Ui(snapshot)) = ui(cx, UiOp::Snapshot { window: 0 }) else {
        panic!("a snapshot");
    };
    assert!(
        snapshot
            .elements
            .iter()
            .any(|element| element.id == format!("{node_id}/1"))
    );
    assert_page_click_refused(cx, &node_id, "snapshot-only");
    assert!(page.clicked().is_empty());
}

#[gpui::test]
fn a_page_served_through_the_webview2_origin_is_snapshot_only(cx: &mut TestAppContext) {
    use crate::kagan::web_panel::FakeControl;

    let (_page, _window, _data) = open_board(cx, vec![FakeControl::new("button", "Send")]);
    let node_id = panel_node_id(WEB_PANEL, "board");
    assert_page_click_refused(cx, &node_id, "plugin preview window");
}

#[gpui::test]
fn a_surface_cannot_reach_another_plugins_panel(cx: &mut TestAppContext) {
    use crate::kagan::web_panel::FakeControl;

    let (_page, _window, _data) = open_board(cx, vec![FakeControl::new("button", "Send")]);
    let other = PluginId("dev.test.other".into());
    let snapshot = run(
        cx,
        Op::Surface(SurfaceOp::Snapshot {
            plugin: other.clone(),
            id: "board".into(),
            diff: false,
        }),
    );
    assert!(
        matches!(snapshot, Err(OpError::NotFound(_))),
        "{snapshot:?}"
    );
    let clicked = run(
        cx,
        Op::Surface(SurfaceOp::Click {
            plugin: other,
            id: "board".into(),
            ref_id: 1,
        }),
    );
    assert!(matches!(clicked, Err(OpError::NotFound(_))), "{clicked:?}");
}

#[gpui::test]
fn synthetic_input_cannot_answer_an_approval_beside_a_web_panel(cx: &mut TestAppContext) {
    let (_page, window, _data) = open_board(cx, vec![]);
    let asked = ask_delete_plugin(cx);
    cx.run_until_parked();
    let name = approval_answer(cx);
    cx.update_window(window, |_, window, cx| {
        crate::ui_dispatch::render_frame(window, cx);
    })
    .unwrap();
    wait_until(cx, |cx| shows(cx, window, "needs-you-header"));
    click(cx, window, "needs-you-header");
    wait_until(cx, |cx| shows(cx, window, &name));
    let refused = ui(
        cx,
        UiOp::Click {
            element_id: name.clone(),
            within: None,
            window: 0,
        },
    );
    assert!(
        matches!(refused, Err(OpError::Invalid(ref message)) if message == UI_PERSON_ONLY),
        "{refused:?}"
    );
    assert_eq!(approvals_waiting(cx), 1);
    click(cx, window, &name);
    assert_eq!(cx.foreground_executor().block_test(asked).unwrap(), "yes");
}

#[gpui::test]
fn a_snapshot_keeps_the_native_tree_and_notes_a_failed_page(cx: &mut TestAppContext) {
    use crate::kagan::web_panel::FakeControl;

    let (board, stage, window, _data) = open_board_and_stage(cx);
    stage.controls(vec![FakeControl::new("button", "Send")]);
    publish_board_and_stage(cx, window);
    board.fail_snapshot();
    let Ok(OpResult::Ui(snapshot)) = ui(cx, UiOp::Snapshot { window: 0 }) else {
        panic!("a snapshot");
    };
    let board_node = panel_node_id(WEB_PANEL, "board");
    let stage_node = panel_node_id(WEB_PANEL, "stage");
    assert!(
        snapshot
            .elements
            .iter()
            .any(|element| element.id.contains("surface-close")),
        "the native tree was lost: {:?}",
        snapshot.elements.iter().map(|e| &e.id).collect::<Vec<_>>()
    );
    assert!(
        snapshot
            .elements
            .iter()
            .any(|element| element.id == board_node)
    );
    let note = snapshot
        .elements
        .iter()
        .find(|element| element.id == format!("{board_node}/note"))
        .expect("the failed page is noted");
    assert_eq!(note.role.as_deref(), Some("Label"));
    assert!(
        note.label
            .as_deref()
            .is_some_and(|label| label.contains("Close and reopen the panel")),
        "{:?}",
        note.label
    );
    assert!(
        snapshot
            .elements
            .iter()
            .any(|element| element.id == format!("{stage_node}/1")),
        "the healthy page's controls were lost"
    );
}

#[cfg(target_os = "macos")]
pub(in crate::tests) const LIFE: &str = "dev.test.web-life";
pub(in crate::tests) const HIDE: &str = "dev.test.web-hide";

#[cfg(target_os = "macos")]
pub(in crate::tests) fn life_script(ready: &Path, seen: &Path) -> String {
    let ready = serde_json::to_string(&ready.display().to_string()).unwrap();
    let seen = serde_json::to_string(&seen.display().to_string()).unwrap();
    format!(
        r#"import {{ next, reply, fail }} from "kagan/jobs";
import {{ writeFile }} from "fs/promises";
    (async () => {{
      await writeFile({ready}, "ready");
      for (;;) {{
        const job = await next();
        try {{
          if (job.kind === "page") await writeFile({seen}, JSON.stringify(job.message));
          reply(job.id, null);
        }} catch (error) {{
          fail(job.id, String(error));
        }}
      }}
    }})();

"#
    )
}

#[cfg(target_os = "macos")]
pub(in crate::tests) fn life_seen(data: &Path) -> std::path::PathBuf {
    kg_core::plugin_data_dir(data, &PluginId(LIFE.into())).join("seen.json")
}

#[cfg(target_os = "macos")]
pub(in crate::tests) fn install_life(data: &Path) {
    let dir = kg_core::plugin_data_dir(data, &PluginId(LIFE.into()));
    std::fs::create_dir_all(&dir).unwrap();
    let ui = data.join("web-life").join("ui");
    std::fs::create_dir_all(&ui).unwrap();
    std::fs::write(ui.join("index.html"), "<p>page</p>").unwrap();
    write_plugin(
        data,
        "web-life",
        &manifest(
            LIFE,
            "Web life",
            json!([
                {"id": "board", "title": "Board", "web": "ui/index.html", "placement": "right"}
            ]),
            false,
        ),
        &life_script(&dir.join("ready"), &dir.join("seen.json")),
    );
}

#[cfg(target_os = "macos")]
pub(in crate::tests) fn open_life(
    cx: &mut TestAppContext,
) -> (
    gpui::Entity<crate::kagan::Kagan>,
    AnyWindowHandle,
    tempfile::TempDir,
    std::path::PathBuf,
) {
    let (kagan, window, data) = open_with_plugins_then(cx, install_life);
    wide(cx, window);
    let task = cx.update(|cx| {
        kg_plugins::PluginHost::global(cx)
            .update(cx, |host, cx| host.load_plugin(&PluginId(LIFE.into()), cx))
    });
    cx.foreground_executor().block_test(task).unwrap();
    let seen = life_seen(data.path());
    let ready = seen.parent().unwrap().join("ready");
    wait_until(cx, |_| ready.is_file());
    let _ = std::fs::remove_file(&seen);
    (kagan, window, data, seen)
}

#[cfg(target_os = "macos")]
pub(in crate::tests) fn missed(seen: &Path, mark: &str) {
    let text = std::fs::read_to_string(seen).unwrap_or_default();
    assert!(!text.contains(mark), "{text}");
}

#[cfg(target_os = "macos")]
pub(in crate::tests) fn life_slot() -> String {
    format!("panel-{LIFE}-board")
}

#[cfg(target_os = "macos")]
#[gpui::test]
fn a_closed_web_panel_gets_no_page_job(cx: &mut TestAppContext) {
    let (_kagan, _window, _data, seen) = open_life(cx);
    let plugin = PluginId(LIFE.into());
    cx.update(|cx| {
        crate::kagan::testing_page(&plugin, "board", "ui/index.html", &life_slot(), true, cx);
        assert!(crate::kagan::inject(
            &plugin,
            "board",
            r#"{"at":"close"}"#,
            cx
        ));
        crate::kagan::forget(&life_slot(), cx);
    });
    open_surface(cx, LIFE, "board").unwrap();
    close_surface(cx, LIFE, "board").unwrap();
    missed(&seen, "close");
    let again = cx.update(|cx| crate::kagan::inject(&plugin, "board", r#"{"at":"after"}"#, cx));
    assert!(!again);
    cx.run_until_parked();
    missed(&seen, "after");
}

#[cfg(target_os = "macos")]
#[gpui::test]
fn a_reloaded_web_panel_gets_no_queued_page_job(cx: &mut TestAppContext) {
    let (_kagan, _window, _data, seen) = open_life(cx);
    cx.update(|cx| {
        let plugin = PluginId(LIFE.into());
        crate::kagan::testing_page(&plugin, "board", "ui/index.html", &life_slot(), true, cx);
        assert!(crate::kagan::inject(
            &plugin,
            "board",
            r#"{"at":"reload"}"#,
            cx
        ));
        assert!(crate::kagan::mark_stale(&life_slot(), cx));
    });
    cx.run_until_parked();
    missed(&seen, "reload");
    run(
        cx,
        Op::Plugin(PluginOp::Reload {
            id: PluginId(LIFE.into()),
            thread_id: None,
        }),
    )
    .unwrap();
    cx.run_until_parked();
    missed(&seen, "reload");
}

#[cfg(target_os = "macos")]
#[gpui::test]
fn a_closed_window_gets_no_page_job(cx: &mut TestAppContext) {
    let (kagan, window, _data, seen) = open_life(cx);
    cx.update(|cx| {
        let plugin = PluginId(LIFE.into());
        crate::kagan::testing_page(&plugin, "board", "ui/index.html", &life_slot(), true, cx);
        assert!(crate::kagan::inject(
            &plugin,
            "board",
            r#"{"at":"window"}"#,
            cx
        ));
    });
    drop(kagan);
    cx.update_window(window, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    missed(&seen, "window");
}

#[cfg(target_os = "macos")]
#[gpui::test]
fn a_page_job_queued_before_close_does_not_reach_the_reopened_panel(cx: &mut TestAppContext) {
    let (_kagan, _window, _data, seen) = open_life(cx);
    let plugin = PluginId(LIFE.into());
    cx.update(|cx| {
        crate::kagan::testing_page(&plugin, "board", "ui/index.html", &life_slot(), true, cx);
        assert!(crate::kagan::queue_page(
            &plugin,
            "board",
            r#"{"at":"stale"}"#,
            cx
        ));
        crate::kagan::forget(&life_slot(), cx);
    });
    cx.update(|cx| {
        crate::kagan::testing_page(&plugin, "board", "ui/index.html", &life_slot(), true, cx);
        assert!(crate::kagan::queue_page(
            &plugin,
            "board",
            r#"{"at":"fresh"}"#,
            cx
        ));
    });
    wait_until(cx, |_| {
        std::fs::read_to_string(&seen)
            .unwrap_or_default()
            .contains("fresh")
    });
    let text = std::fs::read_to_string(&seen).unwrap();
    assert!(!text.contains("stale"), "{text}");
    assert!(text.contains("fresh"), "{text}");
}

#[cfg(target_os = "macos")]
const CLOSED: &str = "dev.test.web-closed";

#[cfg(target_os = "macos")]
fn install_closed(data: &Path) {
    let dir = kg_core::plugin_data_dir(data, &PluginId(CLOSED.into()));
    std::fs::create_dir_all(&dir).unwrap();
    let root = data.join("web-closed");
    let ui = root.join("ui");
    std::fs::create_dir_all(&ui).unwrap();
    std::fs::write(ui.join("index.html"), "<p>page</p>").unwrap();
    let ready = serde_json::to_string(&dir.join("ready").display().to_string()).unwrap();
    let seen = serde_json::to_string(&dir.join("seen.json").display().to_string()).unwrap();
    let script = format!(
        r#"import {{ next, reply }} from "kagan/jobs";
import {{ writeFile }} from "fs/promises";
import process from "process";
    (async () => {{
      await writeFile({ready}, "ready");
      for (;;) {{
        const job = await next();
        if (job.kind === "event") {{
          await writeFile({seen}, JSON.stringify({{
            type: job.type, data: job.data,
            threadId: job.threadId ?? null, projectId: job.projectId ?? null
          }}));
        }}
        reply(job.id, null);
      }}
    }})();
"#
    );
    let mut value = manifest(
        CLOSED,
        "Web closed",
        json!([
            {"id": "board", "title": "Board", "web": "ui/index.html", "placement": "right"},
            {"id": "stage", "title": "Stage", "web": "ui/index.html", "placement": "center"},
            {"id": "other", "title": "Other", "web": "ui/index.html", "placement": "center"},
            {"id": "side-one", "title": "Side One", "web": "ui/index.html", "placement": "left"},
            {"id": "side-two", "title": "Side Two", "web": "ui/index.html", "placement": "left"}
        ]),
        false,
    );
    value["events"] = json!(["panel.closed"]);
    write_plugin(data, "web-closed", &value, &script);
}

#[cfg(target_os = "macos")]
fn open_closed(
    cx: &mut TestAppContext,
) -> (
    gpui::Entity<crate::kagan::Kagan>,
    AnyWindowHandle,
    tempfile::TempDir,
    std::path::PathBuf,
) {
    let (kagan, window, data) = open_with_plugins_then(cx, install_closed);
    wide(cx, window);
    let plugin = PluginId(CLOSED.into());
    let task = cx.update(|cx| {
        kg_plugins::PluginHost::global(cx).update(cx, |host, cx| host.load_plugin(&plugin, cx))
    });
    cx.foreground_executor().block_test(task).unwrap();
    let dir = kg_core::plugin_data_dir(data.path(), &plugin);
    wait_until(cx, |_| dir.join("ready").is_file());
    (kagan, window, data, dir.join("seen.json"))
}

#[cfg(target_os = "macos")]
#[gpui::test]
fn closing_a_web_panel_emits_panel_closed_to_its_plugin(cx: &mut TestAppContext) {
    let (kagan, window, _data, seen) = open_closed(cx);
    open_surface(cx, CLOSED, "board").unwrap();
    wait_until(cx, |cx| shows(cx, window, &web_panel_id(CLOSED, "board")));
    close_surface(cx, CLOSED, "board").unwrap();
    wait_until(cx, |_| {
        std::fs::read_to_string(&seen)
            .unwrap_or_default()
            .contains("panel.closed")
    });
    let event: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&seen).unwrap()).unwrap();
    assert_eq!(event["type"], "panel.closed");
    assert_eq!(event["data"]["panelId"], "board");
    assert_eq!(event["threadId"], serde_json::Value::Null);
    assert_eq!(event["projectId"], serde_json::Value::Null);
    drop(kagan);
}

#[cfg(target_os = "macos")]
#[gpui::test]
fn replacing_a_center_web_panel_emits_panel_closed(cx: &mut TestAppContext) {
    let (_kagan, window, _data, seen) = open_closed(cx);
    open_surface(cx, CLOSED, "stage").unwrap();
    wait_until(cx, |cx| shows(cx, window, &web_panel_id(CLOSED, "stage")));
    open_surface(cx, CLOSED, "other").unwrap();
    wait_until(cx, |cx| shows(cx, window, &web_panel_id(CLOSED, "other")));
    wait_until(cx, |_| {
        std::fs::read_to_string(&seen)
            .unwrap_or_default()
            .contains("\"stage\"")
    });
    let event: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&seen).unwrap()).unwrap();
    assert_eq!(event["type"], "panel.closed");
    assert_eq!(event["data"]["panelId"], "stage");
}

#[cfg(target_os = "macos")]
#[gpui::test]
fn replacing_a_left_web_panel_emits_panel_closed(cx: &mut TestAppContext) {
    let (_kagan, window, _data, seen) = open_closed(cx);
    open_surface(cx, CLOSED, "side-one").unwrap();
    wait_until(cx, |cx| {
        shows(cx, window, &web_panel_id(CLOSED, "side-one"))
    });
    open_surface(cx, CLOSED, "side-two").unwrap();
    wait_until(cx, |cx| {
        shows(cx, window, &web_panel_id(CLOSED, "side-two"))
    });
    wait_until(cx, |_| {
        std::fs::read_to_string(&seen)
            .unwrap_or_default()
            .contains("\"side-one\"")
    });
    let event: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&seen).unwrap()).unwrap();
    assert_eq!(event["type"], "panel.closed");
    assert_eq!(event["data"]["panelId"], "side-one");
}

#[gpui::test]
fn a_plugin_open_url_opens_in_the_builtin_browser(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, |_| {});
    draw_page(cx, window);
    let before = crate::kagan::Kagan::browser_tab_opens_for_test();
    let opened =
        cx.update(|cx| kg_plugins::PluginHost::global(cx).open_url("https://example.com/pr/1"));
    assert!(opened, "no Kagan window accepted the plugin link");
    wait_until(cx, |_| {
        crate::kagan::Kagan::browser_tab_opens_for_test() == before + 1
    });
    assert_eq!(cx.opened_url().as_deref(), Some("https://example.com/pr/1"));
}

#[gpui::test]
fn a_hidden_web_panel_takes_post_and_a_closed_one_refuses(cx: &mut TestAppContext) {
    let (_kagan, _window, _data) = open_with_plugins_then(cx, |_| {});
    let plugin = PluginId(HIDE.into());
    let page = crate::kagan::web_panel::fake_page(HIDE, "board");
    cx.update(|cx| {
        crate::kagan::testing_page(&plugin, "board", "ui/index.html", "board", false, cx);
    });
    let hidden = cx.update(|cx| crate::kagan::post(&plugin, "board", r#"{"hi":1}"#, cx));
    assert_eq!(hidden, Ok(()), "a hidden page missed the post");
    let want = crate::web::page_event(r#"{"hi":1}"#).unwrap();
    assert_eq!(page.scripts(), vec![want]);

    cx.update(|cx| crate::kagan::forget("board", cx));
    let closed = cx.update(|cx| crate::kagan::post(&plugin, "board", r#"{"hi":2}"#, cx));
    assert_eq!(
        closed,
        Err("the web panel is not on screen".into()),
        "a closed panel took a post"
    );
}
