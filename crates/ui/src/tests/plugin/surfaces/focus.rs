use crate::kagan::screen_read;
use std::path::Path;

use gpui_kit::{AnyWindowHandle, AppContext as _, Focusable as _, TestAppContext, px, size};
use kg_core::Workspace;
use kg_domain::{Op, PluginId, PluginOp};

use super::{
    ALPHA, BETA, BLANK, assert_replaced, body, close_surface, emit_open, install_blank,
    install_pair, item, open_surface, run, show_thread, surfaces, terminal_focused, wide,
};
use crate::tests::kagan::{
    click, focused_of, open_with_plugins_then, present, press_key, repo_thread, run_shell, shows,
    wait_until,
};

fn disable_beta(cx: &mut TestAppContext) {
    run(
        cx,
        Op::Plugin(PluginOp::Disable {
            id: PluginId(BETA.into()),
        }),
    )
    .unwrap();
    cx.run_until_parked();
}

fn focus_tool_button(cx: &mut TestAppContext, window: AnyWindowHandle) {
    open_surface(cx, ALPHA, "tool").unwrap();
    wait_until(cx, |cx| shows(cx, window, &body(ALPHA, "tool")));
    click(cx, window, &body(ALPHA, "tool"));
    assert_eq!(focused_of(cx, window, &body(ALPHA, "tool")), Some(true));
}

fn set_plugin(cx: &mut TestAppContext, enabled: bool) {
    let op = if enabled {
        PluginOp::Enable {
            id: PluginId(ALPHA.into()),
        }
    } else {
        PluginOp::Disable {
            id: PluginId(ALPHA.into()),
        }
    };
    run(cx, Op::Plugin(op)).unwrap();
    cx.run_until_parked();
}

#[gpui_kit::test]
fn the_only_left_tool_focuses_a_trigger_that_is_on_screen(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open_with_plugins_then(cx, install_pair);
    wide(cx, window);
    show_thread(cx, window);
    disable_beta(cx);
    close_keeps_the_tools_trigger(cx, window);
    disable_moves_the_only_tool_to_the_door(cx, window);
    settings_keeps_its_focus_when_the_only_tool_goes(cx, window, &kagan);
    a_hidden_sidebar_does_not_focus_tools(cx, window);
    terminal_focus_stays_when_the_only_tool_goes(cx, window, &kagan);
    removal_of_the_only_tool_focuses_the_door(cx, window);
}

fn close_keeps_the_tools_trigger(cx: &mut TestAppContext, window: AnyWindowHandle) {
    focus_tool_button(cx, window);
    close_surface(cx, ALPHA, "tool").unwrap();
    assert_eq!(focused_of(cx, window, "plugins-door"), Some(true));
}

fn disable_moves_the_only_tool_to_the_door(cx: &mut TestAppContext, window: AnyWindowHandle) {
    focus_tool_button(cx, window);
    set_plugin(cx, false);
    assert!(!present(cx, window, &format!("surface-item-{ALPHA}-tool")));
    assert_eq!(focused_of(cx, window, "plugins-door"), Some(true));
}

fn settings_keeps_its_focus_when_the_only_tool_goes(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    kagan: &gpui_kit::Entity<crate::kagan::Kagan>,
) {
    set_plugin(cx, true);
    focus_tool_button(cx, window);
    cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| kagan.open_settings(window, cx));
    })
    .unwrap();
    assert!(!terminal_focused(cx, window, kagan));
    set_plugin(cx, false);
    assert!(!terminal_focused(cx, window, kagan));
    assert!(!present(cx, window, &format!("surface-item-{ALPHA}-tool")));
}

fn a_hidden_sidebar_does_not_focus_tools(cx: &mut TestAppContext, window: AnyWindowHandle) {
    set_plugin(cx, true);
    focus_tool_button(cx, window);
    click(cx, window, "left-sidebar-toggle");
    assert!(
        !shows(cx, window, "plugins-door"),
        "the list and its foot are folded"
    );
    set_plugin(cx, false);
    assert_ne!(focused_of(cx, window, "plugins-door"), Some(true));
    click(cx, window, "left-sidebar-toggle");
}

fn terminal_focus_stays_when_the_only_tool_goes(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    kagan: &gpui_kit::Entity<crate::kagan::Kagan>,
) {
    set_plugin(cx, true);
    open_surface(cx, ALPHA, "page").unwrap();
    wait_until(cx, |cx| shows(cx, window, "surface-page"));
    cx.update_window(window, |_, window, cx| {
        let view = screen_read::terminal_view(kagan.read(cx)).expect("terminal");
        window.focus(&view.focus_handle(cx), cx);
    })
    .unwrap();
    assert!(terminal_focused(cx, window, kagan));
    set_plugin(cx, false);
    assert!(terminal_focused(cx, window, kagan));
    assert!(!shows(cx, window, "surface-page"));
}

fn open_changed_file(cx: &mut TestAppContext, window: AnyWindowHandle, data: &Path) {
    repo_thread(cx, window, data);
    wait_until(cx, |cx| shows(cx, window, "change-notes.txt"));
    click(cx, window, "change-notes.txt");
    wait_until(cx, |cx| shows(cx, window, "review"));
}

#[gpui_kit::test]
fn a_page_and_a_review_take_turns_in_the_center(cx: &mut TestAppContext) {
    let (kagan, window, data) = open_with_plugins_then(cx, install_pair);
    wide(cx, window);
    open_changed_file(cx, window, data.path());
    assert!(!shows(cx, window, "surface-page"));
    assert!(!item(&surfaces(cx), ALPHA, "page").open);

    open_surface(cx, ALPHA, "page").unwrap();
    assert!(shows(cx, window, "surface-page"));
    assert!(item(&surfaces(cx), ALPHA, "page").visible);
    assert!(!shows(cx, window, "review"));

    cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| {
            kagan.open_review("notes.txt".into(), window, cx);
        });
    })
    .unwrap();
    wait_until(cx, |cx| shows(cx, window, "review"));
    assert!(!shows(cx, window, "surface-page"));
    assert!(!item(&surfaces(cx), ALPHA, "page").open);

    cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| kagan.open_settings(window, cx));
    })
    .unwrap();
    cx.run_until_parked();
    assert!(shows(cx, window, "settings-page"));
    assert!(!shows(cx, window, "review"));
    press_key(cx, window, "escape");
    assert!(!shows(cx, window, "review"));
    assert!(!shows(cx, window, "surface-page"));
}

#[gpui_kit::test]
fn a_pending_page_yields_to_a_review(cx: &mut TestAppContext) {
    let (kagan, window, data) = open_with_plugins_then(cx, install_pair);
    wide(cx, window);
    repo_thread(cx, window, data.path());
    wait_until(cx, |cx| shows(cx, window, "change-notes.txt"));
    let reply = cx
        .update_window(window, |_, window, cx| {
            let incoming = emit_open(cx, ALPHA, "page", "lost");
            let kagan = kagan.clone();
            window.defer(cx, move |window, cx| {
                kagan.update(cx, |kagan, cx| {
                    kagan.open_review("notes.txt".into(), window, cx);
                });
            });
            incoming
        })
        .unwrap();
    cx.run_until_parked();
    assert_replaced(&reply);
    assert!(shows(cx, window, "review"));
    assert!(!shows(cx, window, "surface-page"));
    assert!(!item(&surfaces(cx), ALPHA, "page").open);
}

#[gpui_kit::test]
fn a_failed_page_open_keeps_the_review(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open_with_plugins_then(cx, install_blank);
    wide(cx, window);
    open_changed_file(cx, window, data.path());
    // The page body takes whatever height the center has left, so a short window is the miss.
    cx.simulate_window_resize(window, size(px(800.), px(40.)));
    cx.run_until_parked();
    let missed = open_surface(cx, BLANK, "page").unwrap_err();
    assert!(missed.to_string().contains("not on screen"), "{missed}");
    wide(cx, window);
    assert!(shows(cx, window, "review"));
    assert!(!shows(cx, window, "surface-page"));
    assert!(!item(&surfaces(cx), BLANK, "page").open);
}

#[gpui_kit::test]
fn a_tool_and_a_side_leave_the_review_open(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open_with_plugins_then(cx, install_pair);
    wide(cx, window);
    open_changed_file(cx, window, data.path());
    open_surface(cx, ALPHA, "tool").unwrap();
    open_surface(cx, ALPHA, "side").unwrap();
    wait_until(cx, |cx| shows(cx, window, &body(ALPHA, "side")));
    assert!(shows(cx, window, "right-overlay-panel"));
    assert!(shows(cx, window, "review"));
    assert!(shows(cx, window, &body(ALPHA, "tool")));
}

#[gpui_kit::test]
fn a_replaced_page_open_does_not_restore_the_review(cx: &mut TestAppContext) {
    let (kagan, window, data) = open_with_plugins_then(cx, install_pair);
    wide(cx, window);
    open_changed_file(cx, window, data.path());
    let second = run_shell(cx);
    let reply = cx
        .update_window(window, |_, _window, cx| {
            let incoming = emit_open(cx, ALPHA, "page", "lost");
            let (thread_reply, _thread_in) = async_channel::bounded(1);
            let ui = kg_plugins::HostUi::global(cx).expect("host");
            ui.update(cx, |_, cx| {
                cx.emit(kg_plugins::HostUiEvent::OpenThread {
                    id: second.clone(),
                    reply: thread_reply,
                });
            });
            incoming
        })
        .unwrap();
    cx.run_until_parked();
    assert_replaced(&reply);
    assert!(!shows(cx, window, "review"));
    assert!(!shows(cx, window, "surface-page"));
    assert_eq!(
        cx.update(|cx| kagan.read(cx).shown_thread(cx)),
        Some(second)
    );
}

fn removal_of_the_only_tool_focuses_the_door(cx: &mut TestAppContext, window: AnyWindowHandle) {
    set_plugin(cx, true);
    focus_tool_button(cx, window);
    let remove = cx.update(|cx| {
        Workspace::dispatch(
            Op::Plugin(PluginOp::Remove {
                id: PluginId(ALPHA.into()),
                thread_id: None,
            }),
            cx,
        )
    });
    wait_until(cx, |cx| {
        cx.update(|cx| Workspace::global(cx).read(cx).approvals().count()) == 1
    });
    let approval = cx.update(|cx| {
        Workspace::global(cx)
            .read(cx)
            .approvals()
            .next()
            .expect("approval")
            .id
            .clone()
    });
    let answered = cx.update(|cx| Workspace::answer_standalone(approval, "approve".into(), cx));
    cx.foreground_executor().block_test(answered).unwrap();
    cx.foreground_executor().block_test(remove).unwrap();
    cx.run_until_parked();
    assert!(!present(cx, window, &format!("surface-item-{ALPHA}-tool")));
    assert_eq!(focused_of(cx, window, "plugins-door"), Some(true));
}
