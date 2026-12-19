use gpui::{AnyWindowHandle, AppContext as _, Entity, TestAppContext};
use kg_core::Workspace;
use kg_domain::{Op, TerminalOp, ThreadId, ThreadOp};
use serde_json::json;

use crate::kagan::screen_read::{
    right_holds_focus, right_tab, shown_tab, tab_focused, tab_grid, tab_numbers,
};
use crate::kagan::{CloseTerminal, Kagan, NewTerminal, NextTerminal, PreviousTerminal};
use crate::tests::kagan::{
    bounds_of, click, focused_of, open, open_panel_menu, open_settings, present, run_shell,
    selected_of, set_preference, show_panels, shows, value_of, wait_for_output, wait_until,
    with_sh,
};
use crate::tests::plugin::panels::disabled_of;

fn shown(cx: &mut TestAppContext, window: AnyWindowHandle) -> (Entity<Kagan>, ThreadId) {
    with_sh(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    show_panels(cx, window);
    let kagan = cx
        .update(|cx| crate::kagan::front(cx).map(|(_, kagan)| kagan))
        .unwrap();
    (kagan, id)
}

fn add(cx: &mut TestAppContext, window: AnyWindowHandle, item: &str) {
    open_panel_menu(cx, window);
    click(cx, window, item);
}

fn select_tab(cx: &mut TestAppContext, window: AnyWindowHandle, element: &str, menu: &str) {
    if present(cx, window, element) {
        click(cx, window, element);
    } else {
        click(cx, window, "right-tab-more");
        click(cx, window, &format!("right-tab-all-{menu}"));
    }
}

fn tab_text(cx: &mut TestAppContext, kagan: &Entity<Kagan>, number: u32) -> String {
    cx.update(|cx| tab_grid(kagan.read(cx), number, cx))
        .map_or_default(|grid| {
            grid.lines
                .iter()
                .map(|line| line.iter().map(|cell| cell.c).collect::<String>())
                .collect::<Vec<_>>()
                .join("\n")
        })
}

fn tabs(cx: &mut TestAppContext, kagan: &Entity<Kagan>) -> (Vec<u32>, Option<u32>) {
    cx.update(|cx| (tab_numbers(kagan.read(cx)), shown_tab(kagan.read(cx), cx)))
}

fn has_keys(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    kagan: &Entity<Kagan>,
    number: u32,
) -> bool {
    cx.update_window(window, |_, window, cx| {
        tab_focused(kagan.read(cx), number, window, cx)
    })
    .unwrap()
}

// A tab that does not fit is not drawn at all; it moves whole into the `+N` list.
#[gpui::test]
fn a_tab_that_does_not_fit_moves_whole_into_the_all_tabs_menu(cx: &mut TestAppContext) {
    let (_, window, _data) = open(cx);
    let (kagan, _) = shown(cx, window);
    add(cx, window, "right-add-browser");
    add(cx, window, "right-add-terminal");
    wait_for_output(cx, &kagan, |cx| present(cx, window, "right-tab-terminal-1"));
    add(cx, window, "right-add-terminal");
    wait_for_output(cx, &kagan, |cx| present(cx, window, "right-tab-terminal-2"));

    assert!(
        in_view(cx, window, "right-tab-terminal-2"),
        "the chosen tab is drawn whole, never as a cut label"
    );
    assert!(
        !present(cx, window, "right-tab-terminal-1"),
        "a tab the row cannot hold is not drawn at all"
    );
    click(cx, window, "right-tab-all");
    assert!(present(cx, window, "right-tab-all-terminal-1"));
    assert!(present(cx, window, "right-tab-all-changes"));
}

// The row is sized by the width the column is drawn at, never by the saved width: a saved 470
// drawn at 336 must still keep every drawn tab whole.
#[gpui::test]
fn a_saved_right_width_past_the_drawn_column_keeps_every_tab_whole(cx: &mut TestAppContext) {
    let (_, window, _data) = open(cx);
    let (kagan, _) = shown(cx, window);
    add(cx, window, "right-add-browser");
    add(cx, window, "right-add-terminal");
    wait_for_output(cx, &kagan, |cx| present(cx, window, "right-tab-terminal-1"));
    add(cx, window, "right-add-terminal");
    wait_for_output(cx, &kagan, |cx| present(cx, window, "right-tab-terminal-2"));

    set_preference(cx, "main.right-width", json!(470.));
    cx.run_until_parked();
    let drawn = cx.update(|cx| kagan.read(cx).right_width_now(cx));
    assert!(
        drawn + 1. < 470.,
        "the column is drawn narrower than the saved width: {drawn}"
    );
    assert!(
        in_view(cx, window, "right-tab-terminal-2"),
        "the chosen tab is drawn whole"
    );
    for id in [
        "changes",
        "details",
        "right-tab-browser",
        "right-tab-terminal-1",
        "right-tab-terminal-2",
    ] {
        assert!(
            !present(cx, window, id) || in_view(cx, window, id),
            "{id} is drawn whole inside the row"
        );
    }
}

fn in_view(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) -> bool {
    cx.update_window(window, |_, window, _| {
        let bounds = |name: &str| {
            crate::ui_registry::find(window, &gpui::ElementId::Name(name.into()))
                .map(|element| element.bounds)
        };
        let (Some(tab), Some(list)) = (bounds(id), bounds("right-tabs")) else {
            return false;
        };
        tab.left() >= list.left() && tab.right() <= list.right()
    })
    .unwrap()
}

#[gpui::test]
fn the_plus_opens_a_right_terminal_that_takes_the_keys(cx: &mut TestAppContext) {
    let (_, window, _data) = open(cx);
    let (kagan, _) = shown(cx, window);
    assert!(!present(cx, window, "new-terminal"));

    add(cx, window, "right-add-terminal");
    wait_for_output(cx, &kagan, |cx| tabs(cx, &kagan) == (vec![1], Some(1)));
    assert_eq!(selected_of(cx, window, "right-tab-terminal-1"), Some(true));
    assert!(has_keys(cx, window, &kagan, 1));

    cx.simulate_input(window, "printf 'ex%s\\n' tra\n");
    wait_for_output(cx, &kagan, |cx| tab_text(cx, &kagan, 1).contains("extra"));

    select_tab(cx, window, "changes-header", "changes");
    assert_eq!(tabs(cx, &kagan).1, None);
    assert!(shows(cx, window, "center"));
}

#[gpui::test]
fn keys_step_through_terminals_and_closing_one_keeps_the_keyboard_right(cx: &mut TestAppContext) {
    let (_, window, _data) = open(cx);
    let (kagan, _) = shown(cx, window);
    cx.dispatch_action(window, NewTerminal);
    wait_until(cx, |cx| tabs(cx, &kagan) == (vec![1], Some(1)));
    cx.dispatch_action(window, NewTerminal);
    wait_until(cx, |cx| tabs(cx, &kagan) == (vec![1, 2], Some(2)));

    cx.dispatch_action(window, PreviousTerminal);
    wait_until(cx, |cx| tabs(cx, &kagan).1 == Some(1));
    assert!(has_keys(cx, window, &kagan, 1));
    cx.dispatch_action(window, NextTerminal);
    wait_until(cx, |cx| tabs(cx, &kagan).1 == Some(2));

    cx.dispatch_action(window, CloseTerminal);
    wait_until(cx, |cx| tabs(cx, &kagan) == (vec![1], None));
    assert_eq!(focused_of(cx, window, "right-tab-add"), Some(true));
    cx.dispatch_action(window, NextTerminal);
    wait_until(cx, |cx| tabs(cx, &kagan).1 == Some(1));

    click(cx, window, "right-tab-close-terminal-1");
    wait_until(cx, |cx| tabs(cx, &kagan) == (vec![], None));
    assert!(!present(cx, window, "right-tab-terminal-1"));
    assert_eq!(focused_of(cx, window, "right-tab-add"), Some(true));
}

#[gpui::test]
fn a_shell_that_exits_takes_its_right_tab_away(cx: &mut TestAppContext) {
    let (_, window, _data) = open(cx);
    let (kagan, id) = shown(cx, window);
    add(cx, window, "right-add-terminal");
    wait_until(cx, |cx| tabs(cx, &kagan) == (vec![1], Some(1)));
    cx.simulate_input(window, "exit\n");
    wait_until(cx, |cx| tabs(cx, &kagan) == (vec![], None));
    assert!(cx.update(|cx| Workspace::global(cx).read(cx).extras(&id).is_empty()));
    assert_eq!(focused_of(cx, window, "right-tab-add"), Some(true));
}

#[gpui::test]
fn a_terminal_opened_with_kg_shows_as_a_right_tab_without_taking_the_view(cx: &mut TestAppContext) {
    let (_, window, _data) = open(cx);
    let (kagan, id) = shown(cx, window);
    let task = cx.update(|cx| {
        Workspace::dispatch(Op::Thread(ThreadOp::Terminal(TerminalOp::New { id })), cx)
    });
    cx.foreground_executor().block_test(task).unwrap();
    wait_until(cx, |cx| tabs(cx, &kagan) == (vec![1], None));
    assert!(
        !present(cx, window, "right-tab-terminal-1"),
        "a tab the row cannot hold is not drawn"
    );
    click(cx, window, "right-tab-all");
    assert!(present(cx, window, "right-tab-all-terminal-1"));
}

#[gpui::test]
fn a_new_terminal_opens_a_closed_right_sidebar(cx: &mut TestAppContext) {
    let (_, window, _data) = open(cx);
    let (kagan, _) = shown(cx, window);
    click(cx, window, "right-sidebar-toggle");
    wait_until(cx, |cx| !shows(cx, window, "right-sidebar"));
    cx.dispatch_action(window, NewTerminal);
    wait_until(cx, |cx| tabs(cx, &kagan) == (vec![1], Some(1)));
    assert!(shows(cx, window, "right-tab-terminal-1"));
    assert!(has_keys(cx, window, &kagan, 1));
}

#[gpui::test]
fn the_browser_opens_from_the_plus_and_closes(cx: &mut TestAppContext) {
    let (_, window, _data) = open(cx);
    shown(cx, window);
    add(cx, window, "right-add-browser");
    assert_eq!(selected_of(cx, window, "right-tab-browser"), Some(true));
    assert!(shows(cx, window, "browser"));
    open_panel_menu(cx, window);
    assert!(!present(cx, window, "right-add-browser"));
    assert!(present(cx, window, "right-add-terminal"));
    cx.dispatch_action(window, kg_kit::base::actions::Cancel);
    cx.run_until_parked();

    click(cx, window, "right-tab-close-browser");
    assert!(!present(cx, window, "right-tab-browser"));
    assert!(!present(cx, window, "browser"));
    assert_eq!(focused_of(cx, window, "right-tab-add"), Some(true));
}

#[gpui::test]
fn the_browser_tab_asks_for_an_address(cx: &mut TestAppContext) {
    let (_, window, _data) = open(cx);
    shown(cx, window);
    add(cx, window, "right-add-browser");
    assert_eq!(
        crate::tests::kagan::label(cx, window, "browser-hint"),
        "No page open."
    );
    assert_eq!(
        value_of(cx, window, "browser-hint").as_deref(),
        Some("Type an address and press Enter.")
    );
    assert_eq!(disabled_of(cx, window, "browser-back"), Some(true));
    assert!(present(cx, window, "browser-actions"));
    assert!(!present(cx, window, "browser-external"));
    click(cx, window, "browser-actions");
    assert_eq!(disabled_of(cx, window, "browser-external"), Some(true));
}

#[gpui::test]
fn the_browser_toolbar_offers_to_clear_browser_data(cx: &mut TestAppContext) {
    let (_, window, _data) = open(cx);
    shown(cx, window);
    add(cx, window, "right-add-browser");
    assert!(!present(cx, window, "browser-clear"));
    click(cx, window, "browser-actions");
    assert!(present(cx, window, "browser-clear"));
    assert_eq!(
        crate::tests::kagan::label(cx, window, "browser-clear"),
        "Clear browser data"
    );
    assert_eq!(
        crate::tests::kagan::hint_of(cx, window, "browser-clear").as_deref(),
        Some("Clear browser data")
    );
    assert_eq!(disabled_of(cx, window, "browser-clear"), Some(true));
}

#[gpui::test]
fn the_browser_actions_stay_inline_when_the_drawer_is_wide(cx: &mut TestAppContext) {
    let (_, window, _data) = open(cx);
    shown(cx, window);
    set_preference(cx, "main.right-width", json!(470.));
    add(cx, window, "right-add-browser");
    assert!(!present(cx, window, "browser-actions"));
    assert!(present(cx, window, "browser-clear"));
    assert!(present(cx, window, "browser-external"));
}

#[gpui::test]
fn the_browser_actions_menu_keeps_the_right_panel_focus(cx: &mut TestAppContext) {
    let (_, window, _data) = open(cx);
    let (kagan, _) = shown(cx, window);
    add(cx, window, "right-add-browser");
    click(cx, window, "browser-actions");
    assert!(present(cx, window, "browser-actions-menu"));
    assert_eq!(selected_of(cx, window, "browser-actions"), Some(true));
    let held = cx
        .update_window(window, |_, window, cx| {
            right_holds_focus(kagan.read(cx), window, cx)
        })
        .unwrap();
    assert!(held, "the browser actions menu holds the right panel focus");
}

#[gpui::test]
fn the_browser_bar_goes_back_forward_reloads_and_opens_outside(cx: &mut TestAppContext) {
    let (_, window, _data) = open(cx);
    shown(cx, window);
    add(cx, window, "right-add-browser");
    for id in ["browser-back", "browser-forward", "browser-reload"] {
        assert_eq!(disabled_of(cx, window, id), Some(true), "{id}");
    }
    assert!(!present(cx, window, "browser-secure"));

    cx.simulate_input(window, "https://example.com");
    cx.run_until_parked();
    assert!(present(cx, window, "browser-secure"));
    click(cx, window, "browser-actions");
    assert_eq!(disabled_of(cx, window, "browser-external"), Some(false));
    click(cx, window, "browser-external");
    assert_eq!(cx.opened_url().as_deref(), Some("https://example.com/"));
}

#[gpui::test]
fn the_page_shows_only_while_the_browser_tab_is_drawn(cx: &mut TestAppContext) {
    let (_, window, _data) = open(cx);
    let (kagan, _) = shown(cx, window);
    let drawn = |cx: &mut TestAppContext| {
        cx.update(|cx| crate::kagan::screen_read::browser_drawn(kagan.read(cx), cx))
    };
    add(cx, window, "right-add-browser");
    assert!(drawn(cx));
    select_tab(cx, window, "changes-header", "changes");
    assert!(!drawn(cx));
    select_tab(cx, window, "right-tab-browser", "browser");
    assert!(drawn(cx));
    click(cx, window, "right-sidebar-toggle");
    assert!(!drawn(cx));
    click(cx, window, "right-sidebar-toggle");
    assert!(drawn(cx));
    open_settings(cx, window);
    assert!(!drawn(cx));
}

#[gpui::test]
fn closing_the_browser_or_leaving_the_thread_drops_its_page(cx: &mut TestAppContext) {
    let (_, window, _data) = open(cx);
    with_sh(cx);
    let other = run_shell(cx);
    let (kagan, _) = shown(cx, window);
    let address = |cx: &mut TestAppContext| {
        cx.update(|cx| crate::kagan::screen_read::browser_address(kagan.read(cx), cx))
    };
    let refuse = |cx: &mut TestAppContext| {
        cx.simulate_input(window, "javascript:x");
        cx.simulate_keystrokes(window, "enter");
        cx.run_until_parked();
        assert!(shows(cx, window, "browser-note"));
    };
    add(cx, window, "right-add-browser");
    refuse(cx);
    click(cx, window, "right-tab-close-browser");
    add(cx, window, "right-add-browser");
    assert!(!present(cx, window, "browser-note"));
    assert_eq!(address(cx), "");

    refuse(cx);
    click(cx, window, &format!("thread-{}", other.0));
    assert!(!present(cx, window, "right-tab-browser"));
    show_panels(cx, window);
    add(cx, window, "right-add-browser");
    assert!(!present(cx, window, "browser-note"));
    assert_eq!(address(cx), "");
}

// At 320 points the row cannot hold five tabs, so the `+N` menu names every one of them.
#[gpui::test]
fn every_tab_is_reachable_through_the_all_tabs_menu(cx: &mut TestAppContext) {
    let (_, window, _data) = open(cx);
    let (kagan, _) = shown(cx, window);
    add(cx, window, "right-add-browser");
    add(cx, window, "right-add-terminal");
    wait_for_output(cx, &kagan, |cx| present(cx, window, "right-tab-terminal-1"));
    add(cx, window, "right-add-terminal");
    wait_for_output(cx, &kagan, |cx| present(cx, window, "right-tab-terminal-2"));
    click(cx, window, "right-tab-all");
    let titles = [
        ("changes", "Changes"),
        ("details", "Details"),
        ("browser", "Browser"),
        ("terminal-1", "Terminal 1"),
        ("terminal-2", "Terminal 2"),
    ];
    for (id, title) in titles {
        let item = format!("right-tab-all-{id}");
        assert!(present(cx, window, &item), "{title} is in the menu");
        assert_eq!(
            crate::tests::kagan::label(cx, window, &item),
            title,
            "every tab keeps its whole label"
        );
    }
    click(cx, window, "right-tab-all-terminal-2");
    wait_until(cx, |cx| tabs(cx, &kagan).1 == Some(2));
    assert!(
        present(cx, window, "right-tab-terminal-2"),
        "the chosen tab is always drawn"
    );
    let drawn = [
        "changes",
        "details",
        "right-tab-browser",
        "right-tab-terminal-1",
        "right-tab-terminal-2",
    ]
    .into_iter()
    .filter(|id| present(cx, window, id))
    .count();
    assert!(
        drawn < 5,
        "the row drew every tab, so the `+N` gate is lying"
    );
}

// The close sits inside the pill's background, not beside it.
#[gpui::test]
fn the_close_button_sits_inside_its_tab_pill(cx: &mut TestAppContext) {
    let (_, window, _data) = open(cx);
    let (kagan, _) = shown(cx, window);
    add(cx, window, "right-add-terminal");
    wait_for_output(cx, &kagan, |cx| {
        present(cx, window, "right-tab-terminal-1")
            && present(cx, window, "right-tab-close-terminal-1")
    });
    let tab = bounds_of(cx, window, "right-tab-terminal-1");
    let close = bounds_of(cx, window, "right-tab-close-terminal-1");
    assert!(
        close.left() >= tab.left()
            && close.right() <= tab.right()
            && close.top() >= tab.top()
            && close.bottom() <= tab.bottom(),
        "the close sits inside its tab pill"
    );
}

// Closing a tab the person has not chosen leaves the chosen tab alone: without the
// stop on the close click, the click would record the closing tab as selected.
#[gpui::test]
fn closing_an_unselected_tab_keeps_the_selected_tab(cx: &mut TestAppContext) {
    let (_, window, _data) = open(cx);
    let (kagan, _) = shown(cx, window);
    // A wide drawer draws the Browser beside Details, so its close stays clickable
    // while another tab holds the selection.
    set_preference(cx, "main.right-width", json!(470.));
    add(cx, window, "right-add-browser");
    wait_for_output(cx, &kagan, |cx| present(cx, window, "right-tab-browser"));
    select_tab(cx, window, "details-header", "details");
    wait_until(cx, |cx| {
        selected_of(cx, window, "details-header") == Some(true)
    });
    assert!(present(cx, window, "right-tab-close-browser"));
    click(cx, window, "right-tab-close-browser");
    cx.run_until_parked();
    assert!(!present(cx, window, "right-tab-browser"));
    assert!(!present(cx, window, "browser"));
    assert_eq!(selected_of(cx, window, "details-header"), Some(true));
    assert_eq!(cx.update(|cx| right_tab(kagan.read(cx))), "Some(Details)");
}

fn browser_address(cx: &mut TestAppContext, kagan: &Entity<Kagan>) -> String {
    cx.update(|cx| crate::kagan::screen_read::browser_address(kagan.read(cx), cx))
}

fn browser_tabs(cx: &mut TestAppContext, kagan: &Entity<Kagan>) -> Vec<(u32, bool, String)> {
    cx.update(|cx| kagan.read(cx).browser_tabs_for_test())
}

#[gpui::test]
fn browser_tabs_add_switch_and_close(cx: &mut TestAppContext) {
    let (_, window, _data) = open(cx);
    let (kagan, _) = shown(cx, window);
    add(cx, window, "right-add-browser");
    let tabs = browser_tabs(cx, &kagan);
    assert_eq!(tabs.len(), 1);
    let first = tabs[0].0;
    assert_eq!(
        selected_of(cx, window, &format!("browser-tab-{first}")),
        Some(true)
    );
    assert_eq!(
        crate::tests::kagan::label(cx, window, &format!("browser-tab-{first}")),
        "New tab"
    );

    click(cx, window, "browser-tab-add");
    let second = browser_tabs(cx, &kagan)[1].0;
    assert_eq!(
        selected_of(cx, window, &format!("browser-tab-{second}")),
        Some(true)
    );
    assert_eq!(
        selected_of(cx, window, &format!("browser-tab-{first}")),
        Some(false)
    );
    click(cx, window, "browser-tab-add");
    let third = browser_tabs(cx, &kagan)[2].0;
    assert_eq!(
        selected_of(cx, window, &format!("browser-tab-{third}")),
        Some(true)
    );

    click(cx, window, &format!("browser-tab-{first}"));
    assert_eq!(
        selected_of(cx, window, &format!("browser-tab-{first}")),
        Some(true)
    );
    assert_eq!(
        selected_of(cx, window, &format!("browser-tab-{third}")),
        Some(false)
    );

    click(cx, window, &format!("browser-tab-close-{second}"));
    assert!(!present(cx, window, &format!("browser-tab-{second}")));
    assert_eq!(
        selected_of(cx, window, &format!("browser-tab-{first}")),
        Some(true)
    );

    click(cx, window, &format!("browser-tab-close-{first}"));
    assert!(!present(cx, window, &format!("browser-tab-{first}")));
    assert_eq!(
        selected_of(cx, window, &format!("browser-tab-{third}")),
        Some(true)
    );

    click(cx, window, &format!("browser-tab-close-{third}"));
    assert!(!present(cx, window, &format!("browser-tab-{third}")));
    let fresh = browser_tabs(cx, &kagan);
    assert_eq!(fresh.len(), 1);
    assert!(fresh[0].1);
    assert_eq!(fresh[0].2, "New tab");
    assert!(present(cx, window, &format!("browser-tab-{}", fresh[0].0)));
}

#[gpui::test]
fn browser_tabs_keep_their_own_address_and_note(cx: &mut TestAppContext) {
    let (_, window, _data) = open(cx);
    let (kagan, _) = shown(cx, window);
    add(cx, window, "right-add-browser");
    let first = browser_tabs(cx, &kagan)[0].0;
    cx.simulate_input(window, "alpha.example");
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    assert_eq!(
        crate::tests::kagan::label(cx, window, &format!("browser-tab-{first}")),
        "alpha.example"
    );
    assert!(shows(cx, window, "browser-note"));

    click(cx, window, "browser-tab-add");
    let second = browser_tabs(cx, &kagan)[1].0;
    assert_eq!(browser_address(cx, &kagan), "");
    assert!(!present(cx, window, "browser-note"));
    cx.simulate_input(window, "beta.example");
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    assert_eq!(
        crate::tests::kagan::label(cx, window, &format!("browser-tab-{second}")),
        "beta.example"
    );

    click(cx, window, &format!("browser-tab-{first}"));
    assert_eq!(browser_address(cx, &kagan), "https://alpha.example/");
    assert_eq!(
        crate::tests::kagan::label(cx, window, &format!("browser-tab-{first}")),
        "alpha.example"
    );

    click(cx, window, &format!("browser-tab-{second}"));
    assert_eq!(browser_address(cx, &kagan), "https://beta.example/");
}

#[gpui::test]
fn browser_tabs_keep_their_own_passkey_banner(cx: &mut TestAppContext) {
    let (_, window, _data) = open(cx);
    let (kagan, _) = shown(cx, window);
    add(cx, window, "right-add-browser");
    let first = browser_tabs(cx, &kagan)[0].0;
    cx.update(|cx| kagan.update(cx, Kagan::block_browser_passkey_for_test));
    cx.update_window(window, |_, window, cx| {
        crate::ui_dispatch::render_frame(window, cx);
    })
    .unwrap();
    assert!(shows(cx, window, "browser-passkey"));
    click(cx, window, "browser-tab-add");
    assert!(!present(cx, window, "browser-passkey"));
    click(cx, window, &format!("browser-tab-{first}"));
    assert!(shows(cx, window, "browser-passkey"));
}
