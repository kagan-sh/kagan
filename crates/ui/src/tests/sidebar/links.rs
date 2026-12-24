use std::time::Duration;

use gpui::{Modifiers, TestAppContext};
use kg_core::{Workspace, WorkspaceEvent};

use crate::kagan::changes::POLL;
use crate::kagan::{NewTerminal, OpenLocalLink, screen_read};
use crate::tests::kagan::{
    cell_point, click, grid_text, host_dimensions, label, open, present, press, release, run_shell,
    shown_row, wait_for_output, wait_for_screen, wait_until,
};

#[gpui::test]
fn a_secondary_click_on_a_printed_link_opens_it(cx: &mut TestAppContext) {
    let (kagan, window, _data) = printed_link(cx);
    let (row, column) = shown_row(cx, &kagan, "http://localhost:4321/x");
    let at = cell_point(cx, window, &kagan, row, column + 3);

    press(cx, window, at, 1, Modifiers::none());
    release(cx, window, at, 1, Modifiers::none());
    assert_eq!(cx.opened_url(), None);

    let secondary = cx.update(|cx| Modifiers::secondary_key(cx));
    press(cx, window, at, 1, secondary);
    release(cx, window, at, 1, secondary);
    assert_eq!(cx.opened_url().as_deref(), Some("http://localhost:4321/x"));
}

#[gpui::test]
fn the_row_over_the_terminal_offers_the_newest_local_link(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    assert!(!present(cx, window, "open-local-link"));
    cx.simulate_input(
        window,
        "printf 'Local: http%s\\nDocs: https://example.com\\n' '://localhost:3000/'\n",
    );
    wait_for_output(cx, &kagan, |cx| {
        cx.executor().advance_clock(POLL);
        present(cx, window, "open-local-link")
    });
    assert_eq!(label(cx, window, "open-local-link"), "Open localhost:3000");
    click(cx, window, "open-local-link");
    assert_eq!(cx.opened_url().as_deref(), Some("http://localhost:3000/"));

    cx.dispatch_action(window, NewTerminal);
    wait_for_output(cx, &kagan, |cx| present(cx, window, "right-tab-terminal-1"));
    cx.simulate_input(window, "printf 'http%s\\n' '://127.0.0.1:5173'\n");
    wait_for_output(cx, &kagan, |cx| {
        cx.executor().advance_clock(POLL);
        label(cx, window, "open-local-link") == "Open 127.0.0.1:5173"
    });
    cx.dispatch_action(window, OpenLocalLink);
    cx.run_until_parked();
    assert_eq!(cx.opened_url().as_deref(), Some("http://127.0.0.1:5173"));
}

fn printed_link(
    cx: &mut TestAppContext,
) -> (
    gpui::Entity<crate::kagan::Kagan>,
    gpui::AnyWindowHandle,
    tempfile::TempDir,
) {
    let (kagan, window, data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.simulate_input(window, "printf 'at http%s now\\n' '://localhost:4321/x'\n");
    wait_for_screen(cx, &kagan, |cx| {
        grid_text(cx, &kagan).contains("http://localhost:4321/x")
    });
    (kagan, window, data)
}

fn enable_browser_links(cx: &mut TestAppContext) {
    let set = kg_domain::Op::Preference(kg_domain::PreferenceOp::Set {
        key: kg_domain::prefs::TERMINAL_LINKS_BROWSER.into(),
        value: serde_json::json!(true),
    });
    let task = cx.update(|cx| kg_core::Workspace::dispatch(set, cx));
    cx.foreground_executor().block_test(task).unwrap();
    cx.run_until_parked();
}

fn secondary_click_link(
    cx: &mut TestAppContext,
    kagan: &gpui::Entity<crate::kagan::Kagan>,
    window: gpui::AnyWindowHandle,
) {
    let (row, column) = shown_row(cx, kagan, "http://localhost:4321/x");
    let at = cell_point(cx, window, kagan, row, column + 3);
    let secondary = cx.update(|cx| Modifiers::secondary_key(cx));
    press(cx, window, at, 1, secondary);
    release(cx, window, at, 1, secondary);
}

#[gpui::test]
fn a_link_opens_in_the_browser_tab_when_the_switch_is_on(cx: &mut TestAppContext) {
    let (kagan, window, _data) = printed_link(cx);
    enable_browser_links(cx);
    secondary_click_link(cx, &kagan, window);
    let before = crate::kagan::browser::TAB_OPENS.load(std::sync::atomic::Ordering::SeqCst);
    enable_browser_links(cx);
    secondary_click_link(cx, &kagan, window);
    wait_until(cx, |cx| cx.opened_url().is_some());
    let opened =
        crate::kagan::browser::TAB_OPENS.load(std::sync::atomic::Ordering::SeqCst) - before;
    assert_eq!(
        opened, 1,
        "the switch on did not send the link to the Browser tab"
    );
    // Headless cannot make a web page, so the tab falls back to the system browser.
    assert_eq!(cx.opened_url().as_deref(), Some("http://localhost:4321/x"));
}

#[gpui::test]
fn a_link_with_the_switch_off_opens_the_system_browser(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let before = crate::kagan::browser::TAB_OPENS.load(std::sync::atomic::Ordering::SeqCst);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.simulate_input(window, "printf 'at http%s now\\n' '://localhost:4321/x'\n");
    wait_for_screen(cx, &kagan, |cx| {
        grid_text(cx, &kagan).contains("http://localhost:4321/x")
    });
    secondary_click_link(cx, &kagan, window);
    wait_until(cx, |cx| cx.opened_url().is_some());
    let opened =
        crate::kagan::browser::TAB_OPENS.load(std::sync::atomic::Ordering::SeqCst) - before;
    assert_eq!(opened, 0, "the switch off sent a link to the Browser tab");
    assert_eq!(cx.opened_url().as_deref(), Some("http://localhost:4321/x"));
}

#[gpui::test]
fn screen_events_throttle_the_local_link_read(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.run_until_parked();
    let loads = |cx: &mut TestAppContext| cx.update(|cx| kagan.read(cx).link_loads_for_test());
    let before = loads(cx);
    for _ in 0..5 {
        cx.update(|cx| {
            Workspace::global(cx).update(cx, |_, cx| {
                cx.emit(WorkspaceEvent::Screen(id.clone(), None));
            });
        });
        cx.run_until_parked();
    }
    assert_eq!(
        loads(cx) - before,
        1,
        "a screen event burst read the links more than once"
    );
    cx.executor().advance_clock(Duration::from_millis(250));
    cx.run_until_parked();
    assert_eq!(
        loads(cx) - before,
        2,
        "the throttled burst never caught up after the interval"
    );
    cx.executor().advance_clock(Duration::from_millis(250));
    cx.run_until_parked();
    cx.update(|cx| {
        Workspace::global(cx).update(cx, |_, cx| {
            cx.emit(WorkspaceEvent::Screen(id.clone(), None));
        });
    });
    cx.run_until_parked();
    assert_eq!(loads(cx) - before, 3);
}

#[gpui::test]
fn a_local_link_bar_tells_the_program_it_has_fewer_rows(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    wait_until(cx, |cx| {
        let fitted = cx.update(|cx| screen_read::terminal_fitted(kagan.read(cx), cx));
        fitted == Some(host_dimensions(cx, &id))
    });
    let before = host_dimensions(cx, &id);
    cx.simulate_input(window, "printf 'Local: http%s\\n' '://localhost:3000/'\n");
    wait_for_output(cx, &kagan, |cx| {
        cx.executor().advance_clock(POLL);
        present(cx, window, "open-local-link")
    });
    wait_until(cx, |cx| {
        let fitted = cx.update(|cx| screen_read::terminal_fitted(kagan.read(cx), cx));
        let now = host_dimensions(cx, &id);
        fitted == Some(now) && now.1 < before.1
    });
    let after = host_dimensions(cx, &id);
    assert_eq!(
        after.0, before.0,
        "the link bar changed the columns: {before:?} -> {after:?}"
    );
    assert!(
        after.1 < before.1,
        "the program kept its old rows: {before:?} -> {after:?}"
    );
}
